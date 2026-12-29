//! Package deltas: what a modded package changed relative to the game's own
//! file, as a `.tdelta` the launcher applies over whatever the file is when
//! the mod is enabled. Mods then ship a few kilobytes instead of whole
//! packages, and two mods editing different objects of the same package
//! compose.
//!
//! An object is addressed by its path (`Outer.Inner.Name`), never by its
//! export index: indices shift when two mods add exports. The delta is a
//! small package of its own (the "mini package"): its exports are the added
//! and changed objects with their payloads, its imports are every object
//! those payloads refer to, both the real imports of the edited package and
//! the exports of the base package the delta does not carry (resolved by
//! path at apply time). A JSON header describes the operations, the kind of
//! every reference and the hashes the applier checks for drift. Payloads
//! are remapped through [`crate::visit`], the same walk the editor's
//! cross-package copy uses, so names and references survive the move.
//!
//! What is compared is a *canonical* form of each export, independent of
//! the package's tables: names as text, references as `class|path`
//! descriptors, in order of first appearance, plus the written payload.
//! A recompiled script package therefore only differs where its sources did.
//!
//! **Shared objects** (version 2): a large payload (a mesh, a texture) can
//! live outside the delta, in an *object file* named by the SHA-256 of its
//! bytes. An object file is a one-export package of its own whose names and
//! imports follow the object's content only, so the same object changed in
//! several packages (a seekfree package each) gives the same file, and a mod
//! ships it once: the cooker writes `shared/<hash>.tobj` at the mod root and
//! every delta refers to it by hash. The op keeps its export (table entry) in
//! the mini package; `shared: {hash, refs}` says where its payload is and
//! how the object file's imports resolve (the same descriptors as `refs`).
//! [`Delta::read`] finds object files in a `shared/` folder next to the
//! delta or above it (the installed mod's folder).
//!
//! File layout: `TDLT`, u32 version, u32 json length, json, u32 image
//! length, image (the mini package, uncompressed); version 2 adds u32 count
//! and, per embedded object file, u32 hash length, hash (hex), u32 length,
//! bytes. The image and the object files are LZMA-compressed (an `.xz`
//! stream, recognised by its magic) unless that would not make them
//! smaller. A delta without shared objects or compression is written as
//! version 1. Version 3 is version 2 with `patch` ops whose properties are
//! compressed against the base object (`from`, a changed movie's RawData):
//! only such deltas say 3, so an older reader refuses them instead of
//! applying an empty patch.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use md5::{Digest as _, Md5};
use sha2::Sha256;
use serde_json::{json, Value};
use tempest_unrealscript::objects::Layout;
use tempest_upk::io::{Error, FName, PackageIndex, Reader, Result, Writer};
use tempest_upk::{ObjectExport, Package, WriteOptions};

use crate::edit::Editor;
use crate::object::{is_script_class, none_name, package_layout, parse_export, write_parsed, write_parsed_sized, Parsed};
use crate::reflect::ClassDb;
use crate::visit::{visit_parsed, Visitor};

pub const MAGIC: &[u8; 4] = b"TDLT";
/// The version deltas (and digests) are written as, unless they need [`NEWEST`].
pub const VERSION: u32 = 2;
/// A delta with a `patch` op compressed against the base object.
pub const PATCH_FROM: u32 = 3;
/// The newest version this build reads: a delta carrying a shader cache
/// whose names are the mini package's ([`CACHE_NAMES`]). Older builds copied
/// a cache's bytes with the edited package's name numbers in them, and would
/// write a cache the game cannot read from such a delta: they refuse it.
pub const NEWEST: u32 = 4;
/// Header flag of a delta whose shader caches carry names of its mini
/// package (and of their object file), remapped like any other object's.
pub const CACHE_NAMES: &str = "cacheNames";
/// Payloads at least this large become shared object files when sharing is on.
pub const SHARE_MIN: usize = 16 * 1024;
/// Extension of a shared object file.
pub const SHARED_EXT: &str = "tobj";

/// Magic of an LZMA (`.xz`) stream: compressed images and object files start with it.
const XZ_MAGIC: &[u8; 6] = b"\xFD7zXZ\x00";

/// Compress with LZMA2 at the strongest preset (dictionary sized to the data,
/// so a reader needs no more memory than the data itself); the bytes as they
/// are when that is not smaller.
pub fn pack(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    use xz2::stream::{Check, Filters, LzmaOptions, Stream};
    let packed = (|| -> Option<Vec<u8>> {
        // Preset 9: "extreme" (9e) measured the same size on game data, slower.
        // zstd was measured on every part of a 5-package mod (214 MB): at the
        // same speed (level 19) it is 17 % bigger, at the same size never.
        let mut opts = LzmaOptions::new_preset(9).ok()?;
        // The dictionary covers the whole input (up to 256 MiB): objects far apart
        // in a package are often alike (skins, LODs), and the reader needs no more
        // memory than that.
        opts.dict_size(dict_for(bytes.len()));
        let mut filters = Filters::new();
        filters.lzma2(&opts);
        // One stream on one core: splitting it into blocks to use more cores
        // lost 22 % on a 100 MB image (similar objects far apart no longer
        // match); callers compress several things at once instead.
        let stream = Stream::new_stream_encoder(&filters, Check::None).ok()?;
        let mut enc = xz2::write::XzEncoder::new_stream(Vec::new(), stream);
        enc.write_all(bytes).ok()?;
        enc.finish().ok()
    })();
    match packed {
        Some(p) if p.len() < bytes.len() => p,
        _ => bytes.to_vec(),
    }
}

/// How a mod is compressed: the smallest file (LZMA level 9), or a faster
/// build (zstd level 12). Measured on every part of a 5-package mod (214 MB,
/// 10 cores): LZMA 59.9 MB in 12.4 s, zstd 12 77.9 MB in 1.8 s. Readers tell
/// them apart by their magic, so either installs the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Compression {
    #[default]
    Small,
    Fast,
    /// Not compressed (a mod project's edit files, `split`).
    None,
}

impl Compression {
    pub fn parse(s: &str) -> Compression {
        if s.eq_ignore_ascii_case("fast") { Compression::Fast } else { Compression::Small }
    }
}

/// Magic of a zstd frame: what [`Compression::Fast`] writes.
const ZSTD_MAGIC: &[u8; 4] = b"\x28\xB5\x2F\xFD";

/// zstd level 12 with long-distance matching (window up to 128 MiB); the bytes
/// as they are when that is not smaller.
fn pack_fast(bytes: &[u8]) -> Vec<u8> {
    use zstd::zstd_safe::CParameter;
    let window = (usize::BITS - bytes.len().max(1 << 20).leading_zeros()).min(27);
    let packed = (|| -> Option<Vec<u8>> {
        let mut c = zstd::bulk::Compressor::new(12).ok()?;
        c.set_parameter(CParameter::WindowLog(window)).ok()?;
        c.set_parameter(CParameter::EnableLongDistanceMatching(true)).ok()?;
        c.compress(bytes).ok()
    })();
    match packed {
        Some(p) if p.len() < bytes.len() => p,
        _ => bytes.to_vec(),
    }
}

/// [`pack`] or [`pack_fast`].
pub fn pack_with(bytes: &[u8], c: Compression) -> Vec<u8> {
    match c {
        Compression::Small => pack(bytes),
        Compression::Fast => pack_fast(bytes),
        Compression::None => bytes.to_vec(),
    }
}

/// LZMA dictionary for `len` bytes: the whole input (rounded up to 1 MiB,
/// at most 256 MiB), so data far apart still matches.
fn dict_for(len: usize) -> u32 {
    (len.max(4096).div_ceil(1 << 20) * (1 << 20)).min(256 << 20) as u32
}

/// Memory an LZMA encoder takes for `len` bytes (about 12 times its dictionary at preset 9).
fn pack_memory(len: usize) -> usize {
    dict_for(len) as usize * 12 + (64 << 20)
}

/// [`pack`] over many inputs on every core, biggest first, never running more
/// encoders at once than fit in a memory budget (an encoder of a 100 MB input
/// takes over a gigabyte).
pub fn pack_all(inputs: &[&[u8]]) -> Vec<Vec<u8>> {
    pack_all_with(&inputs.iter().map(|b| (*b, Compression::Small)).collect::<Vec<_>>())
}

/// [`pack_all`], each input with its own compression.
pub fn pack_all_with(inputs: &[(&[u8], Compression)]) -> Vec<Vec<u8>> {
    const BUDGET: usize = 6 << 30;
    let mut order: Vec<usize> = (0..inputs.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(inputs[i].0.len()));
    let free = std::sync::Mutex::new(BUDGET);
    let freed = std::sync::Condvar::new();
    let packed = parallel_map(&order, |&i| {
        let (bytes, c) = inputs[i];
        let need = if c == Compression::Small { pack_memory(bytes.len()).min(BUDGET) } else { 256 << 20 };
        {
            let mut f = free.lock().unwrap();
            while *f < need {
                f = freed.wait(f).unwrap();
            }
            *f -= need;
        }
        let out = pack_with(bytes, c);
        *free.lock().unwrap() += need;
        freed.notify_all();
        out
    });
    let mut out: Vec<Vec<u8>> = vec![Vec::new(); inputs.len()];
    for (&i, p) in order.iter().zip(packed) {
        out[i] = p;
    }
    out
}

/// The stream a large payload goes to: objects alike compress together, and
/// streams compress in parallel. Textures are grouped by kind (diffuse,
/// normal, mask…): on game data that is as small as all textures in one
/// stream, while splitting a kind lost 20 %.
fn stream_key(class: &str, path: &str) -> String {
    let c = class.to_ascii_lowercase();
    if !c.contains("texture") {
        return c;
    }
    let n = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let kind = if has(&["nrm", "norm"]) {
        "normal"
    } else if has(&["msk", "mask", "rgb"]) {
        "mask"
    } else if has(&["spc", "spec"]) {
        "specular"
    } else if has(&["emis", "glow"]) {
        "emissive"
    } else if has(&["dif", "albedo", "color", "col"]) || n.ends_with("_d") {
        "diffuse"
    } else {
        "other"
    };
    format!("{c}:{kind}")
}

/// Streams smaller than this stay in the image.
const STREAM_MIN: usize = 1 << 20;

/// The bytes [`pack`] made (or bytes that were stored as they are).
pub fn unpack(bytes: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    if bytes.starts_with(ZSTD_MAGIC) {
        let mut out = Vec::new();
        let mut d = zstd::stream::read::Decoder::new(bytes).map_err(|e| Error::Format(format!("compressed delta data: {e}")))?;
        d.window_log_max(27).map_err(|e| Error::Format(format!("compressed delta data: {e}")))?;
        d.read_to_end(&mut out).map_err(|e| Error::Format(format!("compressed delta data: {e}")))?;
        return Ok(out);
    }
    if !bytes.starts_with(XZ_MAGIC) {
        return Ok(bytes.to_vec());
    }
    let mut out = Vec::with_capacity(xz_size(bytes).unwrap_or(0).min(1 << 32));
    xz2::read::XzDecoder::new_multi_decoder(bytes).read_to_end(&mut out).map_err(|e| Error::Format(format!("compressed delta data: {e}")))?;
    Ok(out)
}

/// The uncompressed size an `.xz` file's index gives (its last stream's):
/// the output is allocated once instead of grown by doubling.
fn xz_size(bytes: &[u8]) -> Option<usize> {
    let n = bytes.len();
    if n < 24 || &bytes[n - 2..] != b"YZ" {
        return None;
    }
    let backward = (u32::from_le_bytes(bytes[n - 8..n - 4].try_into().ok()?) as usize + 1) * 4;
    let mut index = bytes.get(n.checked_sub(12 + backward)?..n - 12)?;
    let mut varint = || {
        let mut v = 0u64;
        for i in 0..9 {
            let (&b, rest) = index.split_first()?;
            index = rest;
            v |= u64::from(b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    };
    if varint()? != 0 {
        return None;
    }
    let records = varint()?;
    let mut total = 0u64;
    for _ in 0..records {
        varint()?;
        total = total.checked_add(varint()?)?;
    }
    usize::try_from(total).ok()
}

/// Compress `bytes` with zstd at its strongest level, using `dict` (the base
/// object's bytes) as a raw-content dictionary: a changed mesh or texture
/// costs about what changed in it.
pub fn pack_from(dict: &[u8], bytes: &[u8]) -> Option<Vec<u8>> {
    pack_from_level(dict, bytes, 19)
}

/// Whether [`pack_from`] is worth it for `bytes`: a quick zstd pass with and
/// without the base object (the strong pass only runs when it is).
fn worth_from(dict: &[u8], bytes: &[u8]) -> bool {
    let alone = zstd::bulk::compress(bytes, 9).map(|z| z.len()).unwrap_or(usize::MAX);
    pack_from_level(dict, bytes, 9).is_some_and(|z| z.len() * 100 < alone * 80)
}

/// The base object goes in as a prefix (what `zstd --patch-from` does): as a
/// dictionary, the fast levels and long matching barely use a large one (a
/// 7 MB movie: 6 MB instead of 10 KB at level 9). The frame is the same kind,
/// read by [`unpack_from`]'s raw-content dictionary.
fn pack_from_level(dict: &[u8], bytes: &[u8], level: i32) -> Option<Vec<u8>> {
    use zstd::zstd_safe::{CCtx, CParameter};
    let mut c = CCtx::try_create()?;
    c.set_parameter(CParameter::CompressionLevel(level)).ok()?;
    c.set_parameter(CParameter::WindowLog(27)).ok()?;
    c.set_parameter(CParameter::EnableLongDistanceMatching(true)).ok()?;
    c.ref_prefix(dict).ok()?;
    let mut out = Vec::with_capacity(zstd::zstd_safe::compress_bound(bytes.len()));
    c.compress2(&mut out, bytes).ok()?;
    Some(out)
}

/// The bytes [`pack_from`] made, given the same dictionary.
pub fn unpack_from(dict: &[u8], packed: &[u8], size: usize) -> Result<Vec<u8>> {
    use zstd::zstd_safe::DParameter;
    let mut d = zstd::bulk::Decompressor::with_dictionary(dict).map_err(|e| Error::Format(format!("zstd: {e}")))?;
    d.set_parameter(DParameter::WindowLogMax(27)).map_err(|e| Error::Format(format!("zstd: {e}")))?;
    d.decompress(packed, size).map_err(|e| Error::Format(format!("zstd: {e}")))
}

/// MD5 of an object's bytes, as hex (what a `from` op's dictionary must match).
fn bytes_hash(b: &[u8]) -> String {
    hex(&Md5::digest(b))
}

/// A delta: its JSON header, the mini package image and the shared object
/// files it uses (by hash; loaded or embedded).
#[derive(Clone, Debug, Default)]
pub struct Delta {
    pub header: Value,
    pub image: Vec<u8>,
    pub shared: BTreeMap<String, Vec<u8>>,
    /// Where the shared object files not in `shared` come from, one at a time
    /// as the ops applying them run ([`Delta::read_lazy`]).
    pub source: Option<SharedSource>,
    /// Payloads compressed against the base object (by mini export): see [`pack_from`].
    pub from: BTreeMap<usize, Vec<u8>>,
    /// Large payloads grouped by kind ([`stream_key`]), each compressed on its
    /// own; an op's `stream: [s, offset, len]` says where its payload is.
    pub streams: Vec<Vec<u8>>,
    /// How the file is compressed when written (not stored: readers detect it).
    pub compression: Compression,
}

/// A shared object file's bytes: held by its delta, or loaded for one op.
pub enum SharedBytes<'d> {
    Held(&'d [u8]),
    Loaded(std::sync::Arc<Vec<u8>>),
}

impl std::ops::Deref for SharedBytes<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            SharedBytes::Held(b) => b,
            SharedBytes::Loaded(b) => b,
        }
    }
}

/// A shared object file's bytes by hash, for [`Delta::source`].
#[derive(Clone)]
pub struct SharedSource(pub std::sync::Arc<SharedLoad>);

/// Loads a shared object file by hash.
pub type SharedLoad = dyn Fn(&str) -> Result<std::sync::Arc<Vec<u8>>> + Send + Sync;

impl std::fmt::Debug for SharedSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedSource")
    }
}

/// How [`create_with`] builds a delta.
#[derive(Clone, Debug, Default)]
pub struct CreateOptions {
    /// Move payloads of at least this many bytes into shared object files.
    pub share_min: Option<usize>,
    /// What changes, not how small it can be stored: no payloads compressed
    /// against their base object (previews; `patch` ops are still made).
    pub fast: bool,
    /// Share only these objects (by hash); the others stay in the delta's own
    /// image, where they compress together with the objects like them.
    pub share_only: Option<std::sync::Arc<HashSet<String>>>,
    /// How the delta is compressed when written; [`Compression::Fast`] also
    /// compresses payloads against their base object at a lower level.
    pub compression: Compression,
}

/// `f` over `items` on every core, results in order.
pub fn parallel_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(items.len().max(1));
    if threads <= 1 {
        return items.iter().map(&f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    let slots = std::sync::Mutex::new(&mut out);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                slots.lock().unwrap()[i] = Some(r);
            });
        }
    });
    out.into_iter().map(|r| r.expect("every item mapped")).collect()
}

/// One operation of the header, as the launcher and the Studio see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Op {
    /// `add`, `set` or `delete`.
    pub op: String,
    pub path: String,
    pub class: String,
    /// Canonical hash of the base object a `set` replaces (hex), when known.
    pub base: Option<String>,
    /// Export of the mini package carrying the payload (`add` / `set`).
    pub export: Option<usize>,
    /// Hash of the shared object file holding the payload instead.
    pub shared: Option<String>,
    /// A `patch` op: `{remove: [[name, index]…], after: [[name, index] | null…]}`
    /// (the mini export holds only the changed properties).
    pub patch: Option<Value>,
    /// The payload is compressed against the base object: `{hash, size}` (the
    /// MD5 of the base object's bytes, the payload's size).
    pub from: Option<Value>,
    /// The payload is in a stream: `(stream, offset, length)`.
    pub stream: Option<(usize, usize, usize)>,
}

impl Delta {
    pub fn kind(&self) -> &str {
        self.header["kind"].as_str().unwrap_or("")
    }

    /// Game-relative path of the file the delta applies to.
    pub fn target(&self) -> &str {
        self.header["target"].as_str().unwrap_or("")
    }

    pub fn ops(&self) -> Vec<Op> {
        self.header["ops"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|o| Op {
                        op: o["op"].as_str().unwrap_or("").to_string(),
                        path: o["path"].as_str().unwrap_or("").to_string(),
                        class: o["class"].as_str().unwrap_or("").to_string(),
                        base: o["base"].as_str().map(str::to_string),
                        export: o["export"].as_u64().map(|v| v as usize),
                        shared: o["shared"]["hash"].as_str().map(str::to_string),
                        patch: o.get("patch").cloned(),
                        from: o.get("from").cloned(),
                        stream: o["stream"].as_array().and_then(|a| Some((a.first()?.as_u64()? as usize, a.get(1)?.as_u64()? as usize, a.get(2)?.as_u64()? as usize))),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn layout(&self) -> Layout {
        Layout { editor_data: self.header["layout"]["editor_data"].as_bool().unwrap_or(true) }
    }

    /// Classes the delta adds that the applier's class database may not know.
    pub fn added_classes(&self) -> Vec<String> {
        self.ops().into_iter().filter(|o| o.op == "add" && o.class.eq_ignore_ascii_case("Class")).map(|o| o.path.rsplit('.').next().unwrap_or("").to_string()).collect()
    }

    /// Hashes of the shared object files the delta's ops use.
    pub fn shared_hashes(&self) -> Vec<String> {
        let mut out: Vec<String> = self.ops().into_iter().filter_map(|o| o.shared).collect();
        out.sort();
        out.dedup();
        out
    }

    /// The delta with its shared object files embedded: one self-contained file.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.encode(true)
    }

    /// The delta without its shared object files (they are written next to it,
    /// see [`Delta::write_shared`]).
    pub fn to_bytes_external(&self) -> Vec<u8> {
        self.encode(false)
    }

    /// What [`Delta::assemble`] compresses: the image, then every stream (and,
    /// when `embed`, every shared object file the ops use).
    pub fn parts(&self, embed: bool) -> Vec<&[u8]> {
        let mut parts: Vec<&[u8]> = vec![&self.image];
        parts.extend(self.streams.iter().map(|s| s.as_slice()));
        if embed {
            parts.extend(self.shared_hashes().iter().filter_map(|h| self.shared.get(h)).map(|b| b.as_slice()));
        }
        parts
    }

    fn encode(&self, embed: bool) -> Vec<u8> {
        let parts: Vec<(&[u8], Compression)> = self.parts(embed).into_iter().map(|b| (b, self.compression)).collect();
        self.assemble(pack_all_with(&parts), embed)
    }

    /// The file, from [`Delta::parts`] compressed with [`pack`] (in the same order).
    pub fn assemble(&self, packed: Vec<Vec<u8>>, embed: bool) -> Vec<u8> {
        let mut packed = packed.into_iter();
        let hashes = self.shared_hashes();
        let image = packed.next().unwrap_or_default();
        let streams: Vec<Vec<u8>> = (0..self.streams.len()).map(|_| packed.next().unwrap_or_default()).collect();
        let compressed = image.len() != self.image.len() || image.starts_with(XZ_MAGIC);
        let patch_from = self.header["ops"].as_array().is_some_and(|ops| ops.iter().any(|o| o.get("patch").is_some() && o.get("from").is_some()));
        let caches = self.header[CACHE_NAMES] == json!(true)
            && self.header["ops"].as_array().is_some_and(|ops| ops.iter().any(|o| o["op"] != "delete" && o["class"].as_str().is_some_and(is_cache_class)));
        let version = if caches {
            NEWEST
        } else if patch_from {
            PATCH_FROM
        } else if hashes.is_empty() && !compressed && self.from.is_empty() && self.streams.is_empty() {
            1
        } else {
            VERSION
        };
        let mut header = self.header.clone();
        header["version"] = json!(version);
        let json = serde_json::to_vec(&header).unwrap_or_default();
        let mut w = Writer::new();
        w.bytes(MAGIC);
        w.u32(version);
        w.u32(json.len() as u32);
        w.bytes(&json);
        w.u32(image.len() as u32);
        w.bytes(&image);
        if version >= 2 {
            let embedded: Vec<&String> = if embed { hashes.iter().filter(|h| self.shared.contains_key(*h)).collect() } else { Vec::new() };
            w.u32(embedded.len() as u32);
            for h in embedded {
                let bytes = packed.next().unwrap_or_default();
                w.u32(h.len() as u32);
                w.bytes(h.as_bytes());
                w.u32(bytes.len() as u32);
                w.bytes(&bytes);
            }
            w.u32(self.from.len() as u32);
            for (k, bytes) in &self.from {
                w.u32(*k as u32);
                w.u32(bytes.len() as u32);
                w.bytes(bytes);
            }
            w.u32(streams.len() as u32);
            for bytes in &streams {
                w.u32(bytes.len() as u32);
                w.bytes(bytes);
            }
        }
        w.into_inner()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Delta> {
        let mut r = Reader::new(bytes);
        if r.take(4)? != MAGIC {
            return Err(Error::Format("not a Tempest delta (bad magic)".into()));
        }
        let version = r.u32()?;
        if version == 0 || version > NEWEST {
            return Err(Error::Format(format!("delta version {version} is not supported (this build reads up to {NEWEST}); update Tempest")));
        }
        let n = r.u32()? as usize;
        let header: Value = serde_json::from_slice(r.take(n)?).map_err(|e| Error::Format(format!("delta header: {e}")))?;
        let n = r.u32()? as usize;
        let image = unpack(r.take(n)?)?;
        let mut shared = BTreeMap::new();
        if version >= 2 {
            let count = r.u32()?;
            for _ in 0..count {
                let n = r.u32()? as usize;
                let hash = String::from_utf8_lossy(r.take(n)?).to_string();
                let n = r.u32()? as usize;
                let bytes = unpack(r.take(n)?)?;
                shared.insert(hash, bytes);
            }
        }
        let mut from = BTreeMap::new();
        if version >= 2 && r.remaining() >= 4 {
            let count = r.u32()?;
            for _ in 0..count {
                let k = r.u32()? as usize;
                let n = r.u32()? as usize;
                from.insert(k, r.take(n)?.to_vec());
            }
        }
        let mut packed_streams: Vec<&[u8]> = Vec::new();
        if version >= 2 && r.remaining() >= 4 {
            let count = r.u32()?;
            for _ in 0..count {
                let n = r.u32()? as usize;
                packed_streams.push(r.take(n)?);
            }
        }
        let streams = parallel_map(&packed_streams, |b| unpack(b)).into_iter().collect::<Result<Vec<_>>>()?;
        Ok(Delta { header, image, shared, source: None, from, streams, compression: Compression::Small })
    }

    /// Read a delta and the shared object files it uses: embedded ones, else
    /// `shared/<hash>.tobj` in the delta's folder or any folder above it (a
    /// mod's `deltas/…` tree keeps them at the mod root).
    pub fn read(path: impl AsRef<Path>) -> Result<Delta> {
        Delta::read_with(path, &load_shared)
    }

    /// [`Delta::read`] with the shared object files from `load` (file, hash),
    /// on every core.
    pub fn read_with(path: impl AsRef<Path>, load: &(dyn Fn(&Path, &str) -> Result<Vec<u8>> + Sync)) -> Result<Delta> {
        let path = path.as_ref();
        let mut d = Delta::from_bytes(&std::fs::read(path)?)?;
        let missing: Vec<String> = d.shared_hashes().into_iter().filter(|h| !d.shared.contains_key(h)).collect();
        let loaded = parallel_map(&missing, |hash| {
            let file = shared_file_for(path, hash).ok_or_else(|| Error::Format(format!("{}: shared object {hash}.{SHARED_EXT} not found (expected in a shared/ folder of the mod)", path.display())))?;
            load(&file, hash).map_err(|e| Error::Format(format!("{}: {e}", path.display())))
        });
        for (hash, bytes) in missing.into_iter().zip(loaded) {
            d.shared.insert(hash, bytes?);
        }
        Ok(d)
    }

    /// A delta file's header alone (no payloads): what a batch plans with.
    pub fn read_header(path: impl AsRef<Path>) -> Result<Delta> {
        let bytes = std::fs::read(path)?;
        let mut r = Reader::new(&bytes);
        if r.take(4)? != MAGIC {
            return Err(Error::Format("not a Tempest delta (bad magic)".into()));
        }
        r.u32()?;
        let n = r.u32()? as usize;
        let header: Value = serde_json::from_slice(r.take(n)?).map_err(|e| Error::Format(format!("delta header: {e}")))?;
        Ok(Delta { header, ..Default::default() })
    }

    /// The shared object files the delta at `path` uses that have a file
    /// (hash, file), in the order its ops apply them: what [`SharedPrefetch`]
    /// decodes ahead. Embedded ones and missing ones are left to [`Delta::read`].
    pub fn shared_files(&self, path: impl AsRef<Path>) -> Vec<(String, PathBuf)> {
        let mut seen = HashSet::new();
        self.ops().into_iter().filter_map(|o| o.shared).filter(|h| seen.insert(h.clone())).filter_map(|h| Some((h.clone(), shared_file_for(path.as_ref(), &h)?))).collect()
    }

    /// [`Delta::read`] that leaves the shared object files out: each comes
    /// from `load` (file, hash) when the op applying it runs, and is dropped
    /// after, so memory holds one at a time instead of all of them.
    pub fn read_lazy(path: impl AsRef<Path>, load: impl Fn(&Path, &str) -> Result<std::sync::Arc<Vec<u8>>> + Send + Sync + 'static) -> Result<Delta> {
        let path = path.as_ref().to_path_buf();
        let mut d = Delta::from_bytes(&std::fs::read(&path)?)?;
        for hash in d.shared_hashes().into_iter().filter(|h| !d.shared.contains_key(h)) {
            if shared_file_for(&path, &hash).is_none() {
                return Err(Error::Format(format!("{}: shared object {hash}.{SHARED_EXT} not found (expected in a shared/ folder of the mod)", path.display())));
            }
        }
        d.source = Some(SharedSource(std::sync::Arc::new(move |hash: &str| {
            let file = shared_file_for(&path, hash).ok_or_else(|| Error::Format(format!("{}: shared object {hash}.{SHARED_EXT} not found", path.display())))?;
            load(&file, hash).map_err(|e| Error::Format(format!("{}: {e}", path.display())))
        })));
        Ok(d)
    }

    /// A shared object file's bytes: held by the delta, else from its source.
    pub fn shared_object(&self, hash: &str) -> Result<SharedBytes<'_>> {
        if let Some(b) = self.shared.get(hash) {
            return Ok(SharedBytes::Held(b));
        }
        match &self.source {
            Some(src) => Ok(SharedBytes::Loaded((src.0)(hash)?)),
            None => Err(Error::Format(format!("shared object {hash} is missing"))),
        }
    }

    /// Write the delta as one self-contained file.
    pub fn write(&self, path: impl AsRef<Path>) -> Result<()> {
        std::fs::write(path, self.to_bytes())?;
        Ok(())
    }

    /// Write the delta to `path` and its shared object files into `store`
    /// (`<store>/<hash>.tobj`, skipped when already there): how a mod ships
    /// them, once for every delta that uses them.
    pub fn write_shared(&self, path: impl AsRef<Path>, store: impl AsRef<Path>) -> Result<()> {
        let store = store.as_ref();
        let hashes = self.shared_hashes();
        if !hashes.is_empty() {
            std::fs::create_dir_all(store)?;
        }
        let todo: Vec<(PathBuf, &Vec<u8>)> = hashes.iter().filter_map(|h| Some((store.join(format!("{h}.{SHARED_EXT}")), self.shared.get(h)?))).filter(|(f, _)| !f.exists()).collect();
        for (r, (file, _)) in parallel_map(&todo, |(_, b)| pack_with(b, self.compression)).into_iter().zip(&todo) {
            std::fs::write(file, r)?;
        }
        std::fs::write(path, self.to_bytes_external())?;
        Ok(())
    }
}

/// A shared object file's bytes, checked against its hash.
pub fn load_shared(file: &Path, hash: &str) -> Result<Vec<u8>> {
    let bytes = unpack(&std::fs::read(file)?)?;
    if hex(&Sha256::digest(&bytes)) != hash {
        return Err(Error::Format(format!("{} does not match its hash", file.display())));
    }
    Ok(bytes)
}

/// Shared object files of a run of jobs (a batch), decoded on every core
/// ahead of the ops that apply them, each once however many jobs use it:
/// what [`Delta::read_lazy`] loads from. Decoding follows the order the jobs
/// apply them in, within `ahead` jobs of the oldest unfinished one, and stops
/// while the decoded objects waiting for their op weigh `budget` bytes; an
/// object a job waits for is decoded whatever the budget.
pub struct SharedPrefetch {
    state: std::sync::Mutex<PrefetchState>,
    changed: std::sync::Condvar,
}

struct PrefetchState {
    /// (first job, hash, file, decoded size estimate), in decoding order.
    queue: Vec<(usize, String, PathBuf, usize)>,
    /// Queue entries started (or decoded on demand).
    started: Vec<bool>,
    position: HashMap<String, usize>,
    next: usize,
    /// The oldest job not finished.
    job: usize,
    ahead: usize,
    budget: usize,
    /// Bytes decoded or decoding, not yet given to their last op.
    held: usize,
    /// Objects a job waits for that no worker has started.
    wanted: Vec<usize>,
    stop: bool,
    slots: HashMap<String, Slot>,
}

struct Slot {
    /// `None` while decoding.
    bytes: Option<std::result::Result<std::sync::Arc<Vec<u8>>, String>>,
    /// Ops still to come ([`SharedPrefetch::take`]).
    uses: usize,
    last_job: usize,
    size: usize,
}

impl SharedPrefetch {
    /// The plan: each job's shared object files (hash, file), in job order
    /// and in the order its ops apply them.
    pub fn new(jobs: &[Vec<(String, PathBuf)>], ahead: usize, budget: usize) -> SharedPrefetch {
        let mut queue: Vec<(usize, String, PathBuf, usize)> = Vec::new();
        let mut slots: HashMap<String, Slot> = HashMap::new();
        for (j, files) in jobs.iter().enumerate() {
            for (hash, file) in files {
                match slots.get_mut(hash) {
                    Some(s) => {
                        s.uses += 1;
                        s.last_job = j;
                    }
                    None => {
                        let size = std::fs::read(file).ok().and_then(|b| xz_size(&b)).unwrap_or_else(|| std::fs::metadata(file).map(|m| m.len() as usize * 4).unwrap_or(0));
                        slots.insert(hash.clone(), Slot { bytes: None, uses: 1, last_job: j, size });
                        queue.push((j, hash.clone(), file.clone(), size));
                    }
                }
            }
        }
        let position = queue.iter().enumerate().map(|(i, q)| (q.1.clone(), i)).collect();
        let started = vec![false; queue.len()];
        SharedPrefetch { state: std::sync::Mutex::new(PrefetchState { queue, started, position, next: 0, job: 0, ahead, budget, held: 0, wanted: Vec::new(), stop: false, slots }), changed: std::sync::Condvar::new() }
    }

    /// Decode until [`SharedPrefetch::stop`]: run on as many threads as there are cores.
    pub fn work(&self) {
        let mut s = self.state.lock().unwrap();
        loop {
            if s.stop {
                return;
            }
            while s.next < s.queue.len() && s.started[s.next] {
                s.next += 1;
            }
            let pick = match s.wanted.pop() {
                Some(i) => Some(i),
                None if s.next < s.queue.len() && s.queue[s.next].0 <= s.job + s.ahead && (s.held == 0 || s.held + s.queue[s.next].3 <= s.budget) => Some(s.next),
                None if s.next >= s.queue.len() => return,
                None => None,
            };
            let Some(i) = pick else {
                s = self.changed.wait(s).unwrap();
                continue;
            };
            if s.started[i] {
                continue;
            }
            s.started[i] = true;
            s.held += s.queue[i].3;
            let (_, hash, file, _) = s.queue[i].clone();
            drop(s);
            let bytes = load_shared(&file, &hash).map(std::sync::Arc::new).map_err(|e| e.to_string());
            s = self.state.lock().unwrap();
            if let Some(slot) = s.slots.get_mut(&hash) {
                slot.bytes = Some(bytes);
            }
            self.changed.notify_all();
        }
    }

    /// Every job before `job` is finished: decoding moves on, and the objects
    /// only those jobs used (ones that failed before applying them) are dropped.
    pub fn finished_before(&self, job: usize) {
        let mut s = self.state.lock().unwrap();
        s.job = job;
        let gone: Vec<String> = s.slots.iter().filter(|(_, slot)| slot.last_job < job).map(|(h, _)| h.clone()).collect();
        for h in gone {
            self.release(&mut s, &h);
        }
        self.changed.notify_all();
    }

    fn release(&self, s: &mut PrefetchState, hash: &str) {
        if let Some(slot) = s.slots.remove(hash) {
            if s.position.get(hash).is_some_and(|&i| s.started[i]) {
                s.held = s.held.saturating_sub(slot.size);
            }
        }
    }

    pub fn stop(&self) {
        self.state.lock().unwrap().stop = true;
        self.changed.notify_all();
    }

    /// A shared object file's bytes for an op, waiting while it is decoded
    /// (first, if no worker has started it); one the plan does not have is
    /// decoded here.
    pub fn take(&self, file: &Path, hash: &str) -> Result<std::sync::Arc<Vec<u8>>> {
        let mut s = self.state.lock().unwrap();
        loop {
            let Some(slot) = s.slots.get_mut(hash) else {
                drop(s);
                return load_shared(file, hash).map(std::sync::Arc::new);
            };
            match &slot.bytes {
                None => {
                    if let Some(&i) = s.position.get(hash) {
                        if !s.started[i] && !s.wanted.contains(&i) {
                            s.wanted.push(i);
                            self.changed.notify_all();
                        }
                    }
                    s = self.changed.wait(s).unwrap();
                }
                Some(Err(e)) => return Err(Error::Format(e.clone())),
                Some(Ok(b)) => {
                    let b = b.clone();
                    slot.uses -= 1;
                    if slot.uses == 0 {
                        self.release(&mut s, hash);
                        self.changed.notify_all();
                    }
                    return Ok(b);
                }
            }
        }
    }
}

/// `shared/<hash>.tobj` in the folder of `delta` or the nearest folder above it.
fn shared_file_for(delta: &Path, hash: &str) -> Option<PathBuf> {
    let name = format!("{hash}.{SHARED_EXT}");
    let mut dir = delta.parent();
    while let Some(d) = dir {
        let f = d.join("shared").join(&name);
        if f.is_file() {
            return Some(f);
        }
        dir = d.parent();
    }
    None
}

// ----------------------------------------------------------------------------
// Canonical form
// ----------------------------------------------------------------------------

/// Table-independent description of a reference: `I|class package|class|path`
/// for an import, `E|class|path` for an export, empty for `None`.
fn describe(pkg: &Package, idx: PackageIndex) -> String {
    if idx.is_null() {
        return String::new();
    }
    let s = if let Some(i) = idx.import_index() {
        let imp = &pkg.imports[i];
        format!("I|{}|{}|{}", pkg.fname_to_string(imp.class_package), pkg.fname_to_string(imp.class_name), pkg.object_path(idx))
    } else {
        format!("E|{}|{}", pkg.class_name_of(idx), pkg.object_path(idx))
    };
    s.to_ascii_lowercase()
}

/// The cooker's zero-size, class-less placeholder (also what `obj delete` leaves).
fn is_placeholder(pkg: &Package, i: usize) -> bool {
    let e = &pkg.exports[i];
    e.class.is_null() && pkg.export_data.get(i).is_none_or(|d| d.is_empty()) && pkg.fname_to_string(e.object_name).eq_ignore_ascii_case("None")
}

/// Renames every name and reference of an object to the order of its first
/// appearance, recording what they were; the written result then depends
/// only on the object.
struct Canon<'a> {
    pkg: &'a Package,
    names: Vec<String>,
    refs: Vec<String>,
    name_map: HashMap<u32, u32>,
    ref_map: HashMap<PackageIndex, PackageIndex>,
}

impl<'a> Canon<'a> {
    fn new(pkg: &'a Package) -> Canon<'a> {
        let none = none_name(pkg);
        Canon { pkg, names: vec!["None".to_string()], refs: Vec::new(), name_map: HashMap::from([(none.index, 0)]), ref_map: HashMap::new() }
    }
}

impl Visitor for Canon<'_> {
    fn name(&mut self, n: &mut FName) {
        let next = self.names.len() as u32;
        let idx = *self.name_map.entry(n.index).or_insert_with(|| {
            self.names.push(self.pkg.name_str(n.index).to_ascii_lowercase());
            next
        });
        n.index = idx;
    }
    fn index(&mut self, i: &mut PackageIndex) {
        if i.is_null() {
            return;
        }
        let next = PackageIndex::export(self.refs.len());
        let m = *self.ref_map.entry(*i).or_insert_with(|| {
            self.refs.push(describe(self.pkg, *i));
            next
        });
        *i = m;
    }
}

fn is_cache_class(class: &str) -> bool {
    class.eq_ignore_ascii_case("ShaderCache")
}

/// A shader cache as builds before [`CACHE_NAMES`] saw it: bytes nothing is renamed in.
fn cache_as_raw(p: &mut Parsed) {
    if let Parsed::Object(o) = p {
        if let crate::object::Native::ShaderCache(c) = &mut o.native {
            o.native = crate::object::Native::Raw(std::mem::take(&mut c.data));
        }
    }
}

/// Canonical hash of export `i`: `None` for a placeholder.
pub fn canonical(db: &ClassDb, pkg: &Package, layout: Layout, i: usize) -> Option<[u8; 16]> {
    canonical_as(db, pkg, layout, i, false)
}

/// The hash builds before [`CACHE_NAMES`] gave a shader cache (over its bytes, name
/// numbers included): what their digests and their deltas' base hashes hold.
fn canonical_before_cache_names(db: &ClassDb, pkg: &Package, layout: Layout, i: usize) -> Option<[u8; 16]> {
    canonical_as(db, pkg, layout, i, true)
}

fn canonical_as(db: &ClassDb, pkg: &Package, layout: Layout, i: usize, raw_caches: bool) -> Option<[u8; 16]> {
    if is_placeholder(pkg, i) {
        return None;
    }
    let e = &pkg.exports[i];
    let mut h = Md5::new();
    // A null class means `UClass`; the compiler writes the same thing as an
    // explicit `Core.Class` import.
    let class_desc = describe(pkg, e.class);
    h.update(if e.class.is_null() || class_desc == "i|core|class|core.class" { "class" } else { class_desc.as_str() });
    h.update(b"\0");
    for r in [e.super_, e.archetype] {
        h.update(describe(pkg, r));
        h.update(b"\0");
    }
    h.update(e.object_flags.to_le_bytes());
    h.update(e.export_flags.to_le_bytes());
    h.update(e.package_flags.to_le_bytes());
    for c in &e.generation_net_object_count {
        h.update(c.to_le_bytes());
    }
    let data = pkg.export_data.get(i).map(|d| d.as_slice()).unwrap_or(&[]);
    let mut p = parse_export(db, pkg, layout, i, data);
    if raw_caches {
        cache_as_raw(&mut p);
    }
    if let Parsed::Raw { data, .. } = &p {
        h.update(b"raw\0");
        h.update(data);
        return Some(h.finalize().into());
    }
    let mut c = Canon::new(pkg);
    let none = none_name(pkg);
    let problems = visit_parsed(&mut p, Some(none.index), &mut c);
    let bytes = write_parsed(&p, layout, FName::new(0));
    for n in &c.names {
        h.update(n.as_bytes());
        h.update(b"\0");
    }
    h.update(b"\x01");
    for r in &c.refs {
        h.update(r.as_bytes());
        h.update(b"\0");
    }
    h.update(b"\x02");
    for p in &problems {
        h.update(p.as_bytes());
    }
    h.update(&bytes);
    if let Ok(want) = std::env::var("TDELTA_DEBUG") {
        let path = pkg.object_path(PackageIndex::export(i));
        if path.eq_ignore_ascii_case(&want) {
            eprintln!("[tdelta] {path}: class={} super={} arch={} flags={:#x}/{:#x}/{:#x} netcounts={:?}", describe(pkg, e.class), describe(pkg, e.super_), describe(pkg, e.archetype), e.object_flags, e.export_flags, e.package_flags, e.generation_net_object_count);
            eprintln!("[tdelta]   names={:?}", c.names);
            eprintln!("[tdelta]   refs={:?}", c.refs);
            eprintln!("[tdelta]   problems={:?} payload={} bytes md5={}", problems, bytes.len(), hex(&Md5::digest(&bytes)));
        }
    }
    Some(h.finalize().into())
}

fn hex(h: &[u8]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// Lower-case path → export, for every export that is not a placeholder.
fn path_index(pkg: &Package) -> HashMap<String, usize> {
    let mut m = HashMap::with_capacity(pkg.exports.len());
    for i in 0..pkg.exports.len() {
        if !is_placeholder(pkg, i) {
            m.insert(pkg.object_path(PackageIndex::export(i)).to_ascii_lowercase(), i);
        }
    }
    m
}

/// The edited package's tables extend the base's (the editor appends; a
/// deleted export becomes a placeholder), so equal payload bytes mean equal
/// objects. A rebuilt package (script recompile) fails this and every
/// export is compared canonically.
fn tables_compatible(base: &Package, edited: &Package) -> bool {
    if edited.names.len() < base.names.len() || edited.imports.len() < base.imports.len() || edited.exports.len() < base.exports.len() {
        return false;
    }
    if base.names.iter().zip(&edited.names).any(|(a, b)| a.name != b.name) {
        return false;
    }
    if base.imports.iter().zip(&edited.imports).any(|(a, b)| a != b) {
        return false;
    }
    for (i, (a, b)) in base.exports.iter().zip(&edited.exports).enumerate() {
        if is_placeholder(edited, i) {
            continue;
        }
        if a.object_name != b.object_name || a.outer != b.outer {
            return false;
        }
    }
    true
}

// ----------------------------------------------------------------------------
// Digest (the Studio's record of a package before it was first saved)
// ----------------------------------------------------------------------------

/// Canonical hash and class of every object of a package: enough to create
/// a delta later without the original file.
pub fn digest(db: &ClassDb, pkg: &Package) -> Value {
    let layout = package_layout(pkg);
    let mut exports = serde_json::Map::new();
    let indices: Vec<usize> = (0..pkg.exports.len()).collect();
    let hashes = tempest_unrealscript::par::map(&indices, |&i| canonical(db, pkg, layout, i));
    for (i, h) in hashes.into_iter().enumerate() {
        if let Some(h) = h {
            let idx = PackageIndex::export(i);
            exports.insert(pkg.object_path(idx).to_ascii_lowercase(), json!([pkg.class_name_of(idx), hex(&h)]));
        }
    }
    json!({ "format": "tdelta-digest", "version": VERSION, "package": pkg.package_name(), "exports": exports })
}

/// What a delta is created against: the base package itself, or its digest.
pub enum Base<'a> {
    Package(&'a Package),
    Digest(&'a Value),
}

// ----------------------------------------------------------------------------
// Create
// ----------------------------------------------------------------------------

enum Change {
    Add(usize),
    /// Edited export, base hash, base export (when the base is a package).
    Set(usize, String, Option<usize>),
}

/// A property's key in an object: its name (any case) and array index.
fn prop_key(pkg: &Package, p: &crate::value::Property) -> (String, i32) {
    (pkg.name_str(p.name.index).to_ascii_lowercase(), p.array_index)
}

/// Table-independent bytes of a parsed object (names and references as text).
fn canon_bytes(pkg: &Package, layout: Layout, mut p: Parsed) -> Vec<u8> {
    let mut c = Canon::new(pkg);
    let none = none_name(pkg);
    let problems = visit_parsed(&mut p, Some(none.index), &mut c);
    let mut out = Vec::new();
    for n in &c.names {
        out.extend_from_slice(n.as_bytes());
        out.push(0);
    }
    out.push(1);
    for r in &c.refs {
        out.extend_from_slice(r.as_bytes());
        out.push(0);
    }
    out.push(2);
    for pr in &problems {
        out.extend_from_slice(pr.as_bytes());
    }
    out.extend_from_slice(&write_parsed(&p, layout, FName::new(0)));
    out
}

/// An object holding one property and nothing else (to compare properties).
fn just(o: &crate::object::Object, p: &crate::value::Property) -> Parsed {
    Parsed::Object(crate::object::Object {
        class: o.class,
        class_name: o.class_name.clone(),
        native_prefix: Vec::new(),
        state_frame: None,
        component: None,
        net_index: 0,
        properties: vec![p.clone()],
        native: crate::object::Native::Raw(Vec::new()),
        is_class: false,
    })
}

/// When `edited` export `i` differs from `base` export `j` only in tagged
/// properties: the changed or added properties (edited's, in its order), the
/// keys of the removed ones and, per changed property, the key of the
/// property before it in the edited object (where an added one goes).
#[allow(clippy::type_complexity)]
fn property_patch(db: &ClassDb, base: &Package, j: usize, edited: &Package, i: usize, eo: &crate::object::Object, layout: Layout) -> Option<(Vec<crate::value::Property>, Vec<Value>, Vec<Value>)> {
    let (a, b) = (&base.exports[j], &edited.exports[i]);
    if describe(base, a.class) != describe(edited, b.class) || describe(base, a.super_) != describe(edited, b.super_) || describe(base, a.archetype) != describe(edited, b.archetype) || a.object_flags != b.object_flags || a.export_flags != b.export_flags || a.package_flags != b.package_flags || a.generation_net_object_count != b.generation_net_object_count {
        return None;
    }
    let bl = package_layout(base);
    let bdata = base.export_data.get(j).map(|d| d.as_slice()).unwrap_or(&[]);
    let Parsed::Object(bo) = parse_export(db, base, bl, j, bdata) else { return None };
    if eo.is_class || bo.is_class || eo.class.is_none() || eo.has_raw_values() || bo.has_raw_values() {
        return None;
    }
    // Everything but the properties must be the same.
    let rest = |pkg: &Package, o: &crate::object::Object, l: Layout| {
        let mut r = o.clone();
        r.properties.clear();
        canon_bytes(pkg, l, Parsed::Object(r))
    };
    if rest(base, &bo, bl) != rest(edited, eo, layout) {
        return None;
    }
    let mut base_props: HashMap<(String, i32), Vec<u8>> = HashMap::new();
    for p in &bo.properties {
        if base_props.insert(prop_key(base, p), canon_bytes(base, bl, just(&bo, p))).is_some() {
            return None;
        }
    }
    let mut seen: HashSet<(String, i32)> = HashSet::new();
    let (mut changed, mut after) = (Vec::new(), Vec::new());
    let mut prev: Option<(String, i32)> = None;
    for p in &eo.properties {
        let k = prop_key(edited, p);
        if !seen.insert(k.clone()) {
            return None;
        }
        if base_props.get(&k) != Some(&canon_bytes(edited, layout, just(eo, p))) {
            changed.push(p.clone());
            after.push(prev.as_ref().map(|(n, x)| json!([n, x])).unwrap_or(Value::Null));
        }
        prev = Some(k);
    }
    let remove: Vec<Value> = bo.properties.iter().map(|p| prop_key(base, p)).filter(|k| !seen.contains(k)).map(|(n, x)| json!([n, x])).collect();
    if changed.is_empty() && remove.is_empty() {
        return None;
    }
    Some((changed, remove, after))
}

/// Compare `edited` with its base and build the delta for `target` (the
/// game-relative path of the file). Returns the delta and warnings about
/// payloads whose references could not be remapped.
pub fn create(db: &ClassDb, base: Base, edited: &Package, target: &str) -> Result<(Delta, Vec<String>)> {
    create_with(db, base, edited, target, CreateOptions::default())
}

/// The summary of a shared object file: what parsing needs (versions, flags),
/// nothing that names the package it came from, so the same object gives the
/// same bytes wherever it was cooked.
pub(crate) fn shared_summary(from: &tempest_upk::Summary) -> tempest_upk::Summary {
    let mut s = from.clone();
    s.folder_name = "None".into();
    s.guid = Default::default();
    // A checksum of the package the object was cooked into.
    s.package_source = 0;
    s.compressed_chunks.clear();
    s.compression_flags = 0;
    s.texture_allocations.clear();
    s.additional_packages_to_cook.clear();
    s.generations = vec![Default::default()];
    s
}

/// [`create`] with options (shared object files).
pub fn create_with(db: &ClassDb, base: Base, edited: &Package, target: &str, opts: CreateOptions) -> Result<(Delta, Vec<String>)> {
    let layout = package_layout(edited);
    let mut shared: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut from: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    // Ops whose payload may be stored against the base object: (op, mini export, base export).
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new();
    let mut warnings = Vec::new();
    let edited_paths = path_index(edited);

    let base_pkg = match &base {
        Base::Package(b) => Some(*b),
        Base::Digest(_) => None,
    };
    // What changed, by path.
    let mut changes: Vec<(String, Change)> = Vec::new();
    let mut deletes: Vec<(String, String)> = Vec::new();
    match base {
        Base::Package(base) => {
            let base_layout = package_layout(base);
            let base_paths = path_index(base);
            // Equal bytes only mean equal objects while every export they can
            // point at still means the same thing: a deleted export (now a
            // placeholder) changes what an untouched reference to it means.
            let deleted_any = base_paths.keys().any(|p| !edited_paths.contains_key(p));
            let fast = !deleted_any && tables_compatible(base, edited);
            // Hashing both sides of every object is most of the work: over the cores.
            let paths: Vec<(&String, usize)> = edited_paths.iter().map(|(p, &i)| (p, i)).collect();
            let found = tempest_unrealscript::par::map(&paths, |&(path, i)| match base_paths.get(path) {
                None => Some(Change::Add(i)),
                Some(&j) => {
                    let (a, b) = (&base.exports[j], &edited.exports[i]);
                    let same_entry = a.class == b.class && a.super_ == b.super_ && a.archetype == b.archetype && a.object_flags == b.object_flags && a.export_flags == b.export_flags;
                    if fast && same_entry && base.export_data.get(j) == edited.export_data.get(i) {
                        return None;
                    }
                    let hb = canonical(db, base, base_layout, j);
                    let he = canonical(db, edited, layout, i);
                    (hb != he).then(|| Change::Set(i, hb.map(|h| hex(&h)).unwrap_or_default(), Some(j)))
                }
            });
            changes.extend(paths.iter().zip(found).filter_map(|((path, _), c)| c.map(|c| ((*path).clone(), c))));
            for (path, &j) in &base_paths {
                if !edited_paths.contains_key(path) {
                    deletes.push((path.clone(), base.class_name_of(PackageIndex::export(j))));
                }
            }
        }
        Base::Digest(d) => {
            let empty = serde_json::Map::new();
            let exports = d["exports"].as_object().unwrap_or(&empty);
            let paths: Vec<(&String, usize)> = edited_paths.iter().map(|(p, &i)| (p, i)).collect();
            let found = tempest_unrealscript::par::map(&paths, |&(path, i)| match exports.get(path) {
                None => Some(Change::Add(i)),
                Some(entry) => {
                    let hb = entry[1].as_str().unwrap_or("");
                    let he = canonical(db, edited, layout, i).map(|h| hex(&h)).unwrap_or_default();
                    // A digest made before caches were hashed by name holds the hash of the bytes.
                    let same = hb == he || is_cache_class(entry[0].as_str().unwrap_or("")) && canonical_before_cache_names(db, edited, layout, i).is_some_and(|h| hex(&h) == hb);
                    (!same).then(|| Change::Set(i, hb.to_string(), None))
                }
            });
            changes.extend(paths.iter().zip(found).filter_map(|((path, _), c)| c.map(|c| ((*path).clone(), c))));
            for (path, entry) in exports {
                if !edited_paths.contains_key(path) {
                    deletes.push((path.clone(), entry[0].as_str().unwrap_or("").to_string()));
                }
            }
        }
    }
    // Outers before their children, then a stable order.
    changes.sort_by(|a, b| (a.0.matches('.').count(), &a.0).cmp(&(b.0.matches('.').count(), &b.0)));
    deletes.sort();

    // The mini package.
    let mut mini = Package::default();
    mini.summary = edited.summary.clone();
    mini.summary.compressed_chunks.clear();
    mini.summary.compression_flags = 0;
    mini.summary.texture_allocations.clear();
    mini.summary.additional_packages_to_cook.clear();
    mini.summary.generations = vec![Default::default()];
    mini.intern_name("None");
    let op_of: HashMap<usize, usize> = changes.iter().enumerate().map(|(k, (_, c))| (match c { Change::Add(i) | Change::Set(i, _, _) => *i }, k)).collect();
    // Reserve the mini exports so references between them resolve to their index.
    for (_, c) in &changes {
        let i = match c { Change::Add(i) | Change::Set(i, _, _) => *i };
        let e = &edited.exports[i];
        let name = edited.object_name(PackageIndex::export(i));
        let export = ObjectExport { object_name: mini.intern_fname(&name), object_flags: e.object_flags, export_flags: e.export_flags, generation_net_object_count: e.generation_net_object_count.clone(), package_guid: e.package_guid, package_flags: e.package_flags, ..Default::default() };
        mini.add_export(export, Vec::new());
    }

    let mut refs: Vec<Value> = Vec::new();
    let mut ref_memo: HashMap<PackageIndex, PackageIndex> = HashMap::new();
    // A reference of the edited package in mini-package coordinates: one of
    // the delta's exports, or an import describing where to find it.
    fn map_ref(edited: &Package, mini: &mut Package, idx: PackageIndex, op_of: &HashMap<usize, usize>, refs: &mut Vec<Value>, memo: &mut HashMap<PackageIndex, PackageIndex>) -> PackageIndex {
        if idx.is_null() {
            return PackageIndex::NONE;
        }
        if let Some(&m) = memo.get(&idx) {
            return m;
        }
        if let Some(i) = idx.export_index() {
            if let Some(&k) = op_of.get(&i) {
                let m = PackageIndex::export(k);
                memo.insert(idx, m);
                return m;
            }
        }
        let outer = map_ref(edited, mini, edited.object_outer(idx), op_of, refs, memo);
        let name = edited.object_name(idx);
        let (class_package, class_name, desc) = if let Some(i) = idx.import_index() {
            let imp = &edited.imports[i];
            (edited.fname_to_string(imp.class_package), edited.fname_to_string(imp.class_name), json!({ "k": "import" }))
        } else {
            let e = &edited.exports[idx.export_index().unwrap()];
            let class_name = edited.class_name_of(idx);
            let class_package = if e.class.is_null() { "Core".to_string() } else { edited.outermost_name(e.class) };
            (class_package, class_name.clone(), json!({ "k": "export", "path": edited.object_path(idx), "class": class_name }))
        };
        let before = mini.imports.len();
        let m = mini.add_import(&class_package, &class_name, outer, &name);
        if mini.imports.len() > before {
            refs.push(desc);
        }
        memo.insert(idx, m);
        m
    }

    let none = none_name(edited);
    let mut ops: Vec<Value> = Vec::new();
    let mut unknown_classes: HashSet<String> = HashSet::new();
    for (k, (path, c)) in changes.iter().enumerate() {
        let (i, op, base_hash, base_j) = match c {
            Change::Add(i) => (*i, "add", None, None),
            Change::Set(i, h, j) => (*i, "set", Some(h.clone()), *j),
        };
        let e = edited.exports[i].clone();
        let table: Vec<PackageIndex> = [e.class, e.super_, e.outer, e.archetype].into_iter().map(|r| map_ref(edited, &mut mini, r, &op_of, &mut refs, &mut ref_memo)).collect();
        {
            let me = &mut mini.exports[k];
            me.class = table[0];
            me.super_ = table[1];
            me.outer = table[2];
            me.archetype = table[3];
        }
        let data = edited.export_data.get(i).map(|d| d.as_slice()).unwrap_or(&[]);
        let mut p = parse_export(db, edited, layout, i, data);
        // An object whose class the database does not know (or with values it
        // could not type) keeps raw bytes, and references inside raw bytes
        // cannot be remapped: the delta would carry this package's indices.
        if let Parsed::Object(o) = &p {
            // A level's class is native and in no package; its properties and
            // what follows them are read all the same.
            let read = matches!(o.native, crate::object::Native::Level(_)) && !o.has_raw_values();
            if o.class.is_none() && !o.properties.is_empty() && !read {
                let class = edited.class_name_of(PackageIndex::export(i));
                if !unknown_classes.contains(&class) {
                    unknown_classes.insert(class.clone());
                    warnings.push(format!("class {class} is not in the class database (wrong -I folder?): references inside its objects are copied as they are"));
                }
            } else if o.has_raw_values() {
                warnings.push(format!("{}: some values could not be typed; references inside them are copied as they are", edited.object_path(PackageIndex::export(i))));
            }
        }
        // Only properties changed: ship those (a `patch`, merged into the
        // object as it is when the delta is applied) instead of the object.
        let mut patch: Option<Value> = None;
        if let (Some(j), Some(bp), Parsed::Object(eo)) = (base_j, base_pkg, &p) {
            if let Some((props, remove, after)) = property_patch(db, bp, j, edited, i, eo, layout) {
                let o = crate::object::Object { class: eo.class, class_name: eo.class_name.clone(), native_prefix: eo.native_prefix.clone(), state_frame: eo.state_frame.clone(), component: eo.component.clone(), net_index: eo.net_index, properties: props, native: crate::object::Native::Raw(Vec::new()), is_class: false };
                p = Parsed::Object(o);
                patch = Some(json!({ "remove": remove, "after": after }));
            }
        }
        let op = if patch.is_some() { "patch" } else { op };
        struct Remap<'s> {
            edited: &'s Package,
            mini: &'s mut Package,
            op_of: &'s HashMap<usize, usize>,
            refs: &'s mut Vec<Value>,
            memo: &'s mut HashMap<PackageIndex, PackageIndex>,
            names: HashMap<u32, u32>,
        }
        impl Visitor for Remap<'_> {
            fn name(&mut self, n: &mut FName) {
                let idx = *self.names.entry(n.index).or_insert_with(|| self.mini.intern_name(self.edited.name_str(n.index)));
                n.index = idx;
            }
            fn index(&mut self, i: &mut PackageIndex) {
                *i = map_ref(self.edited, self.mini, *i, self.op_of, self.refs, self.memo);
            }
        }
        ensure_decoded(&p, edited, &edited.object_path(PackageIndex::export(i)))?;
        let mut remap = Remap { edited, mini: &mut mini, op_of: &op_of, refs: &mut refs, memo: &mut ref_memo, names: HashMap::new() };
        for problem in visit_parsed(&mut p, Some(none.index), &mut remap) {
            warnings.push(format!("{}: {problem}", edited.object_path(PackageIndex::export(i))));
        }
        let mini_none = none_name(&mini);
        let bytes = write_parsed(&p, layout, mini_none);
        let class = edited.class_name_of(PackageIndex::export(i));
        if let Some(patch) = patch {
            // Large changed properties (a movie's RawData) are mostly the
            // base object's bytes: compressed against it below, like objects.
            if let (Some(j), Some(bp), false) = (base_j, base_pkg, opts.fast) {
                if bytes.len() >= 4096 && bp.export_data.get(j).is_some_and(|d| d.len() >= 4096) {
                    candidates.push((ops.len(), k, j));
                }
            }
            mini.set_export_data(k, bytes);
            ops.push(json!({ "op": op, "path": path, "class": class, "base": base_hash, "export": k, "patch": patch }));
            continue;
        }
        if opts.share_min.is_some_and(|min| bytes.len() >= min) {
            // A shared object file: a package of this one export whose names
            // and imports come from the object alone (references to anything
            // else, the delta's other objects included, resolve by path).
            let mut tiny = Package::default();
            tiny.summary = shared_summary(&edited.summary);
            tiny.intern_name("None");
            let name = edited.object_name(PackageIndex::export(i));
            let export = ObjectExport { object_name: tiny.intern_fname(&name), object_flags: e.object_flags, export_flags: e.export_flags, ..Default::default() };
            tiny.add_export(export, Vec::new());
            let self_of: HashMap<usize, usize> = HashMap::from([(i, 0)]);
            let mut trefs: Vec<Value> = Vec::new();
            let mut tmemo: HashMap<PackageIndex, PackageIndex> = HashMap::new();
            let table: Vec<PackageIndex> = [e.class, e.super_, e.outer, e.archetype].into_iter().map(|r| map_ref(edited, &mut tiny, r, &self_of, &mut trefs, &mut tmemo)).collect();
            {
                let te = &mut tiny.exports[0];
                te.class = table[0];
                te.super_ = table[1];
                te.outer = table[2];
                te.archetype = table[3];
            }
            let mut tp = parse_export(db, edited, layout, i, data);
            let mut tremap = Remap { edited, mini: &mut tiny, op_of: &self_of, refs: &mut trefs, memo: &mut tmemo, names: HashMap::new() };
            let _ = visit_parsed(&mut tp, Some(none.index), &mut tremap);
            let tiny_none = none_name(&tiny);
            let tbytes = write_parsed(&tp, layout, tiny_none);
            tiny.set_export_data(0, tbytes);
            let image = tiny.to_bytes(&WriteOptions { compress: false, obscure: false });
            let hash = hex(&Sha256::digest(&image));
            if opts.share_only.as_ref().is_none_or(|only| only.contains(&hash)) {
                shared.insert(hash.clone(), image);
                ops.push(json!({ "op": op, "path": path, "class": class, "base": base_hash, "export": k, "shared": { "hash": hash, "refs": trefs } }));
                continue;
            }
        }
        {
            // A large payload compressed against the base object when that is
            // clearly smaller than compressing it alone (a texture or mesh
            // changed in part, or replaced by a similar one).
            // Decided below, every candidate at once on all cores.
            if let (Some(j), Some(_), false) = (base_j, base_pkg, opts.fast) {
                if bytes.len() >= 4096 && base_pkg.and_then(|bp| bp.export_data.get(j)).is_some_and(|d| d.len() >= 4096) {
                    candidates.push((ops.len(), k, j));
                }
            }
            mini.set_export_data(k, bytes);
            ops.push(json!({ "op": op, "path": path, "class": class, "base": base_hash, "export": k }));
        }
    }
    if let Some(bp) = base_pkg {
        let decided = parallel_map(&candidates, |&(_, k, j)| {
            let (dict, bytes) = (&bp.export_data[j], &mini.export_data[k]);
            if worth_from(dict, bytes) { pack_from_level(dict, bytes, if opts.compression == Compression::Fast { 12 } else { 19 }) } else { None }
        });
        for (&(o, k, j), z) in candidates.iter().zip(decided) {
            let Some(z) = z else { continue };
            ops[o]["from"] = json!({ "hash": bytes_hash(&bp.export_data[j]), "size": mini.export_data[k].len() });
            from.insert(k, z);
            mini.set_export_data(k, Vec::new());
        }
    }
    // Large payloads into streams of their kind (compressed in parallel).
    let mut streams: Vec<Vec<u8>> = Vec::new();
    {
        let mut groups: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for (o, op) in ops.iter().enumerate() {
            let Some(k) = op["export"].as_u64().map(|v| v as usize) else { continue };
            if op.get("patch").is_some() || op.get("shared").is_some() || op.get("from").is_some() || mini.export_data[k].len() < 4096 {
                continue;
            }
            groups.entry(stream_key(op["class"].as_str().unwrap_or(""), op["path"].as_str().unwrap_or(""))).or_default().push((o, k));
        }
        for members in groups.into_values() {
            if members.iter().map(|&(_, k)| mini.export_data[k].len()).sum::<usize>() < STREAM_MIN {
                continue;
            }
            let s = streams.len();
            let mut stream = Vec::new();
            for (o, k) in members {
                let data = std::mem::take(&mut mini.export_data[k]);
                mini.set_export_data(k, Vec::new());
                ops[o]["stream"] = json!([s, stream.len(), data.len()]);
                stream.extend_from_slice(&data);
            }
            streams.push(stream);
        }
    }
    for (path, class) in &deletes {
        ops.push(json!({ "op": "delete", "path": path, "class": class }));
    }

    let image = mini.to_bytes(&WriteOptions { compress: false, obscure: false });
    let header = json!({
        "format": "tdelta",
        "version": VERSION,
        "kind": "upk",
        "target": target,
        "package": Path::new(target).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        "layout": { "editor_data": layout.editor_data },
        CACHE_NAMES: true,
        "refs": refs,
        "ops": ops,
    });
    Ok((Delta { header, image, shared, source: None, from, streams, compression: opts.compression }, warnings))
}

// ----------------------------------------------------------------------------
// Apply
// ----------------------------------------------------------------------------

/// Which operations an [`apply`] pass handles. A delta adding classes is
/// applied in two passes: the script objects first, then, once the class
/// database knows the new classes, the objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    All,
    Script,
    Objects,
}

#[derive(Clone, Debug, Default)]
pub struct Applied {
    pub added: usize,
    pub replaced: usize,
    pub deleted: usize,
    /// Objects a `set` replaced whose base no longer matched what the delta
    /// was made against (another mod or a game update changed them first).
    pub drift: Vec<String>,
    pub warnings: Vec<String>,
    /// Objects an earlier delta had changed whose changes this one replaced
    /// (`path: what`); known only with the original package (`apply_with`).
    pub conflicts: Vec<String>,
    /// Objects an earlier delta had changed, merged with this one's changes
    /// (SWF movies and `ObjectReferencer.ReferencedObjects` arrays).
    pub merged: Vec<String>,
}

/// The bytes of a movie property (`SwfMovie.RawData`), or `None`.
fn movie_bytes(v: &crate::value::Value) -> Option<Vec<u8>> {
    use crate::value::Value;
    let Value::Array(items) = v else { return None };
    let bytes: Vec<u8> = items.iter().map(|v| if let Value::Byte(b) = v { Some(*b) } else { None }).collect::<Option<_>>()?;
    matches!(bytes.get(..3), Some(b"GFX" | b"CFX" | b"FWS" | b"CWS")).then_some(bytes)
}

const REFERENCED_OBJECTS_KEY: &str = "referencedobjects";

/// Whether `class` is `ObjectReferencer` (or a subclass of it), whose
/// `ReferencedObjects` array (`RefPackageReferencer*`, `PackageReferencer`,
/// `StandaloneSeekfreeReference`, etc.) can be 3-way merged across mods.
fn is_object_referencer(db: &ClassDb, class: &str) -> bool {
    class.eq_ignore_ascii_case("ObjectReferencer") || db.class_is_a(class, "ObjectReferencer")
}

fn object_ref_indices(v: &crate::value::Value) -> Option<Vec<PackageIndex>> {
    use crate::value::Value;
    let Value::Array(items) = v else { return None };
    items
        .iter()
        .map(|item| match item {
            Value::Object(idx) => Some(*idx),
            _ => None,
        })
        .collect()
}

fn ref_descriptors(pkg: &Package, v: Option<&crate::value::Value>) -> Option<Vec<Option<String>>> {
    let Some(v) = v else { return Some(Vec::new()) };
    let indices = object_ref_indices(v)?;
    Some(
        indices
            .into_iter()
            .map(|idx| {
                if idx.is_null() || idx.export_index().is_some_and(|i| is_placeholder(pkg, i)) {
                    None
                } else {
                    Some(describe(pkg, idx))
                }
            })
            .collect(),
    )
}

fn same_ref_array(pkg_a: &Package, a: Option<&crate::value::Value>, pkg_b: &Package, b: Option<&crate::value::Value>) -> bool {
    matches!((ref_descriptors(pkg_a, a), ref_descriptors(pkg_b, b)), (Some(da), Some(db)) if da == db)
}

/// 3-way merge of an `ObjectReferencer.ReferencedObjects` array:
/// preserves current refs minus those removed relative to `original`, drops
/// references to deleted export placeholders, and appends refs added by
/// `incoming` without duplicates.
fn merge_object_refs(
    original: &Package,
    base: Option<&crate::value::Value>,
    pkg: &Package,
    cur: Option<&crate::value::Value>,
    incoming: Option<&crate::value::Value>,
) -> Option<crate::value::Value> {
    let base_indices = match base {
        Some(v) => object_ref_indices(v)?,
        None => Vec::new(),
    };
    let cur_indices = match cur {
        Some(v) => object_ref_indices(v)?,
        None => Vec::new(),
    };
    let inc_indices = match incoming {
        Some(v) => object_ref_indices(v)?,
        None => Vec::new(),
    };
    let base_set: HashSet<String> = base_indices
        .into_iter()
        .filter(|idx| !idx.is_null() && !idx.export_index().is_some_and(|i| is_placeholder(original, i)))
        .map(|idx| describe(original, idx))
        .collect();
    let inc_set: HashSet<String> = inc_indices
        .iter()
        .copied()
        .filter(|idx| !idx.is_null() && !idx.export_index().is_some_and(|i| is_placeholder(pkg, i)))
        .map(|idx| describe(pkg, idx))
        .collect();
    let removed: HashSet<&String> = base_set.iter().filter(|d| !inc_set.contains(*d)).collect();

    let mut merged: Vec<PackageIndex> = Vec::with_capacity(cur_indices.len() + inc_indices.len());
    let mut present: HashSet<String> = HashSet::with_capacity(cur_indices.len() + inc_indices.len());
    for idx in cur_indices {
        if idx.is_null() {
            merged.push(idx);
            continue;
        }
        if idx.export_index().is_some_and(|i| is_placeholder(pkg, i)) {
            continue;
        }
        let d = describe(pkg, idx);
        if !removed.contains(&d) {
            present.insert(d);
            merged.push(idx);
        }
    }
    for idx in inc_indices {
        if idx.is_null() || idx.export_index().is_some_and(|i| is_placeholder(pkg, i)) {
            continue;
        }
        let d = describe(pkg, idx);
        if !base_set.contains(&d) && present.insert(d) {
            merged.push(idx);
        }
    }
    Some(crate::value::Value::Array(merged.into_iter().map(crate::value::Value::Object).collect()))
}

fn object_without_referenced_objects(pkg: &Package, layout: Layout, o: &crate::object::Object) -> Vec<u8> {
    let mut r = o.clone();
    r.properties.retain(|p| prop_key(pkg, p) != (REFERENCED_OBJECTS_KEY.to_string(), 0));
    canon_bytes(pkg, layout, Parsed::Object(r))
}

/// Apply `delta` to the open package `ed`.
pub fn apply(db: &ClassDb, ed: &mut Editor, delta: &Delta, phase: Phase) -> Result<Applied> {
    apply_with(db, ed, delta, phase, None)
}

/// An object moving between name tables (into a delta's mini package, or
/// from it into the target) needs every name inside it remapped; a property
/// left raw would keep the other table's indices and name the wrong things
/// (`VectorParameterValues` naming `add_jump`), so it is refused.
pub(crate) fn ensure_decoded(p: &Parsed, pkg: &Package, what: &str) -> Result<()> {
    let Parsed::Object(o) = p else { return Ok(()) };
    let raw = crate::visit::raw_properties(o);
    if raw.is_empty() {
        return Ok(());
    }
    let names: Vec<String> = raw.iter().map(|n| pkg.fname_to_string(*n)).collect();
    Err(Error::Format(format!(
        "{what}: {} could not be decoded (the game's class database is missing or incomplete: keep the package in the game folder or pass -I <CookedPCConsole>), so the names and references in {} cannot be carried between packages",
        names.join(", "),
        if names.len() == 1 { "it" } else { "them" }
    )))
}

/// [`apply`], with the package as it was before any delta was applied
/// (`original`): payloads compressed against their base object (`from`) are
/// decompressed with the object from there, so they still apply after an
/// earlier delta changed the same object. Without it, the object as it is in
/// `ed` is used. With it, changes an earlier delta made are detected: a movie
/// both change is merged tag by tag (`swf::merge`), an `ObjectReferencer`'s
/// `ReferencedObjects` array is 3-way merged, and anything else this delta
/// replaces is listed in [`Applied::conflicts`].
pub fn apply_with(db: &ClassDb, ed: &mut Editor, delta: &Delta, phase: Phase, original: Option<&Package>) -> Result<Applied> {
    let mut out = Applied::default();
    let original_paths = original.map(path_index);
    let mini = Package::parse(&delta.image)?;
    let mini_layout = delta.layout();
    let mini_none = none_name(&mini);
    let refs: Vec<Value> = delta.header["refs"].as_array().cloned().unwrap_or_default();
    let ops = delta.ops();
    // A delta made before caches were renamed carries their bytes as they were in the edited package.
    let cache_names = delta.header[CACHE_NAMES] == json!(true);
    let in_phase = |class: &str| match phase {
        Phase::All => true,
        Phase::Script => is_script_class(class),
        Phase::Objects => !is_script_class(class),
    };

    ed.flush();
    let mut paths = path_index(&ed.pkg);
    let target_layout = ed.layout();
    // Exports from here on are this delta's (in a second phase, the first's too).
    let existing = if phase == Phase::Objects { 0 } else { ed.pkg.exports.len() };

    // Drift is judged against the package as it was before this delta: once
    // the deletes below run, objects that referred to a deleted one hash
    // differently even though nobody else changed them.
    let mut drifted: HashSet<String> = HashSet::new();
    for op in ops.iter().filter(|o| o.op == "set" && in_phase(&o.class)) {
        let (Some(base), Some(&t)) = (&op.base, paths.get(&op.path.to_ascii_lowercase())) else { continue };
        if let Some(h) = canonical(db, &ed.pkg, target_layout, t) {
            let before = || is_cache_class(&op.class) && canonical_before_cache_names(db, &ed.pkg, target_layout, t).is_some_and(|h| hex(&h) == *base);
            if hex(&h) != *base && !before() {
                drifted.insert(op.path.to_ascii_lowercase());
            }
        }
    }

    // Deletes first, so an object deleted and re-created elsewhere does not
    // clash with its old self.
    if phase != Phase::Objects {
        for op in ops.iter().filter(|o| o.op == "delete") {
            if let Some(&t) = paths.get(&op.path.to_ascii_lowercase()) {
                ed.delete(t)?;
                paths.remove(&op.path.to_ascii_lowercase());
                out.deleted += 1;
            } else {
                out.warnings.push(format!("{}: not in the package, nothing to delete", op.path));
            }
        }
    }

    // Pass 1: every changed object gets its export (existing, or appended),
    // whatever the phase, so a class applied now can point at the default
    // object whose payload only arrives in the next phase.
    let mut target_of: HashMap<usize, usize> = HashMap::new();
    for op in ops.iter().filter(|o| o.op != "delete") {
        let Some(k) = op.export else { continue };
        let key = op.path.to_ascii_lowercase();
        if op.op == "patch" && !paths.contains_key(&key) {
            // A patch changes properties of an object; without it there is nothing to change.
            if in_phase(&op.class) {
                out.warnings.push(format!("{}: not in the package, its property changes were skipped", op.path));
            }
            continue;
        }
        let t = match paths.get(&key) {
            Some(&t) => {
                if in_phase(&op.class) && (op.op == "set" || op.op == "patch") {
                    if drifted.contains(&key) {
                        out.drift.push(op.path.clone());
                    }
                    out.replaced += 1;
                }
                t
            }
            None => {
                let me = &mini.exports[k];
                let name = mini.object_name(PackageIndex::export(k));
                let export = ObjectExport { object_name: ed.pkg.intern_fname(&name), object_flags: me.object_flags, export_flags: me.export_flags, generation_net_object_count: me.generation_net_object_count.clone(), package_guid: me.package_guid, package_flags: me.package_flags, ..Default::default() };
                let t = ed.add_export(export, Vec::new());
                paths.insert(key, t);
                out.added += 1;
                t
            }
        };
        target_of.insert(k, t);
    }

    // References of the mini package in the target's coordinates.
    struct Resolver<'s> {
        mini: &'s Package,
        refs: &'s [Value],
        target_of: &'s HashMap<usize, usize>,
        memo: HashMap<PackageIndex, PackageIndex>,
        warnings: Vec<String>,
    }
    impl Resolver<'_> {
        fn resolve(&mut self, ed: &mut Editor, paths: &mut HashMap<String, usize>, idx: PackageIndex) -> PackageIndex {
            if idx.is_null() {
                return PackageIndex::NONE;
            }
            if let Some(&m) = self.memo.get(&idx) {
                return m;
            }
            let m = if let Some(k) = idx.export_index() {
                match self.target_of.get(&k) {
                    Some(&t) => PackageIndex::export(t),
                    // An object of another pass: already in the package by now.
                    None => paths.get(&self.mini.object_path(idx).to_ascii_lowercase()).map(|&t| PackageIndex::export(t)).unwrap_or(PackageIndex::NONE),
                }
            } else {
                let k = idx.import_index().unwrap();
                let desc = self.refs.get(k).cloned().unwrap_or(Value::Null);
                if desc["k"].as_str() == Some("export") {
                    let path = desc["path"].as_str().unwrap_or("");
                    let class = desc["class"].as_str().unwrap_or("");
                    match paths.get(&path.to_ascii_lowercase()) {
                        Some(&t) => PackageIndex::export(t),
                        None if class.eq_ignore_ascii_case("Package") => {
                            // A group the base lacks: recreate it under its outer.
                            let outer = self.resolve(ed, paths, self.mini.imports[k].outer);
                            let core = ed.pkg.add_import("Core", "Package", PackageIndex::NONE, "Core");
                            let class = ed.pkg.add_import("Core", "Class", core, "Package");
                            let flags = (0..ed.pkg.exports.len()).find(|&i| ed.pkg.is_class(PackageIndex::export(i), "Package")).map(|i| ed.pkg.exports[i].object_flags).unwrap_or(0);
                            let name = self.mini.object_name(idx);
                            let export = ObjectExport { object_name: ed.pkg.intern_fname(&name), class, outer, object_flags: flags, ..Default::default() };
                            let t = ed.add_export(export, Vec::new());
                            paths.insert(path.to_ascii_lowercase(), t);
                            PackageIndex::export(t)
                        }
                        None => {
                            self.warnings.push(format!("{path} ({class}) is not in the package; the reference was cleared"));
                            PackageIndex::NONE
                        }
                    }
                } else {
                    ed.ensure_import(self.mini, idx)
                }
            };
            self.memo.insert(idx, m);
            m
        }
    }
    let mut res = Resolver { mini: &mini, refs: &refs, target_of: &target_of, memo: HashMap::new(), warnings: Vec::new() };

    // Pass 2: table entries and payloads.
    let target_none = none_name(&ed.pkg);
    for op in ops.iter().filter(|o| o.op != "delete" && in_phase(&o.class)) {
        let Some(k) = op.export else { continue };
        let Some(&t) = target_of.get(&k) else { continue };
        // A payload compressed against the base object: that object must be
        // the one the delta was made from.
        let from_data: Option<Vec<u8>> = match (&op.from, delta.from.get(&k)) {
            (Some(f), Some(z)) => {
                let want = f["hash"].as_str().unwrap_or("");
                let size = f["size"].as_u64().unwrap_or(0) as usize;
                let dict = match (original, &original_paths) {
                    (Some(o), Some(op_paths)) => op_paths.get(&op.path.to_ascii_lowercase()).and_then(|&j| o.export_data.get(j)).cloned(),
                    _ => ed.pkg.export_data.get(t).cloned(),
                };
                match dict.filter(|d| bytes_hash(d) == want) {
                    Some(d) => Some(unpack_from(&d, z, size)?),
                    None => {
                        out.warnings.push(format!("{}: the mod was made from another version of this object (the game file differs); it was left unchanged", op.path));
                        out.replaced = out.replaced.saturating_sub(1);
                        out.drift.retain(|d| d != &op.path);
                        continue;
                    }
                }
            }
            _ => None,
        };
        if let Some(patch) = &op.patch {
            // The changed properties, in the target's names and references…
            let data = from_data.as_deref().or(mini.export_data.get(k).map(|d| d.as_slice())).unwrap_or(&[]);
            let Parsed::Object(mut pm) = parse_export(db, &mini, mini_layout, k, data) else {
                out.warnings.push(format!("{}: the property changes could not be read", op.path));
                continue;
            };
            {
                struct PatchRemap<'s, 'r, 'e> {
                    res: &'s mut Resolver<'r>,
                    ed: &'s mut Editor<'e>,
                    paths: &'s mut HashMap<String, usize>,
                    names: HashMap<u32, u32>,
                }
                impl Visitor for PatchRemap<'_, '_, '_> {
                    fn name(&mut self, n: &mut FName) {
                        let mini = self.res.mini;
                        let idx = *self.names.entry(n.index).or_insert_with(|| self.ed.pkg.intern_name(mini.name_str(n.index)));
                        n.index = idx;
                    }
                    fn index(&mut self, i: &mut PackageIndex) {
                        *i = self.res.resolve(self.ed, self.paths, *i);
                    }
                }
                let mut wrapped = Parsed::Object(pm);
                ensure_decoded(&wrapped, &mini, &op.path)?;
                let mut remap = PatchRemap { res: &mut res, ed, paths: &mut paths, names: HashMap::new() };
                for problem in visit_parsed(&mut wrapped, Some(mini_none.index), &mut remap) {
                    out.warnings.push(format!("{}: {problem}", op.path));
                }
                let Parsed::Object(o) = wrapped else { unreachable!() };
                pm = o;
            }
            // …merged into the object as it is now.
            let tdata = ed.pkg.export_data.get(t).cloned().unwrap_or_default();
            let Parsed::Object(mut pt) = parse_export(db, &ed.pkg, target_layout, t, &tdata) else {
                out.warnings.push(format!("{}: the object could not be read; its property changes were skipped", op.path));
                continue;
            };
            // The object before any delta, to tell what an earlier one changed.
            let before = match (original, &original_paths) {
                (Some(o), Some(op_paths)) => op_paths.get(&op.path.to_ascii_lowercase()).and_then(|&j| match parse_export(db, o, target_layout, j, o.export_data.get(j)?) {
                    Parsed::Object(x) => Some(x),
                    _ => None,
                }),
                _ => None,
            };
            let key_of = |v: &Value| -> Option<(String, i32)> { Some((v[0].as_str()?.to_ascii_lowercase(), v[1].as_i64()? as i32)) };
            let mut remove: Vec<(String, i32)> = patch["remove"].as_array().map(|a| a.iter().filter_map(key_of).collect()).unwrap_or_default();
            let after: Vec<Option<(String, i32)>> = patch["after"].as_array().map(|a| a.iter().map(key_of).collect()).unwrap_or_default();
            let is_ref_obj = is_object_referencer(db, &op.class);
            let ref_key = (REFERENCED_OBJECTS_KEY.to_string(), 0);
            let pkg = &ed.pkg;
            if is_ref_obj && remove.contains(&ref_key) {
                if let (Some(o), Some(b)) = (original, &before) {
                    if let Some(pos) = pt.properties.iter().position(|p| prop_key(pkg, p) == ref_key) {
                        let base_val = b.properties.iter().find(|p| prop_key(o, p) == ref_key).map(|p| &p.value);
                        let cur_val = &pt.properties[pos].value;
                        if !same_ref_array(o, base_val, pkg, Some(cur_val)) {
                            if let Some(merged_val) = merge_object_refs(o, base_val, pkg, Some(cur_val), None) {
                                let keep = matches!(&merged_val, crate::value::Value::Array(items) if !items.is_empty());
                                if keep {
                                    pt.properties[pos].value = merged_val;
                                    remove.retain(|rk| rk != &ref_key);
                                    out.merged.push(op.path.clone());
                                }
                            }
                        }
                    }
                }
            }
            pt.properties.retain(|p| !remove.contains(&prop_key(pkg, p)));
            for (n, mut np) in pm.properties.into_iter().enumerate() {
                let k = prop_key(pkg, &np);
                if let Some(pos) = pt.properties.iter().position(|p| prop_key(pkg, p) == k) {
                    let was = match (original, &before) {
                        (Some(o), Some(b)) => Some((o, b.properties.iter().find(|p| prop_key(o, p) == k).map(|p| &p.value))),
                        _ => None,
                    };
                    let now = &pt.properties[pos].value;
                    if is_ref_obj && k == ref_key {
                        if let Some((o, base_val)) = was {
                            if !same_ref_array(o, base_val, pkg, Some(now)) && !same_ref_array(pkg, Some(now), pkg, Some(&np.value)) {
                                match merge_object_refs(o, base_val, pkg, Some(now), Some(&np.value)) {
                                    Some(merged_val) => {
                                        np.value = merged_val;
                                        out.merged.push(op.path.clone());
                                    }
                                    None => out.conflicts.push(format!("{}: both change {}", op.path, k.0)),
                                }
                            }
                        }
                        pt.properties[pos] = np;
                        continue;
                    }
                    // An earlier delta changed this property (or added it) and this one changes it too.
                    if let Some((_, base_val)) = was.filter(|(_, w)| *w != Some(now) && np.value != *now) {
                        let merged = match (base_val.and_then(movie_bytes), movie_bytes(now), movie_bytes(&np.value)) {
                            (Some(b), Some(o), Some(t)) => Some(crate::swf::merge::merge3(&b, &o, &t)),
                            _ => None,
                        };
                        match merged {
                            Some(Ok(m)) => {
                                np.value = crate::value::Value::Array(m.bytes.into_iter().map(crate::value::Value::Byte).collect());
                                out.merged.push(op.path.clone());
                                // Tags both change: this delta's version was kept.
                                out.conflicts.extend(m.overridden.into_iter().map(|what| format!("{}: {what}", op.path)));
                            }
                            Some(Err(c)) => out.conflicts.push(format!("{}: {} (the whole movie)", op.path, c.0)),
                            None => out.conflicts.push(format!("{}: both change {}", op.path, k.0)),
                        }
                    }
                    pt.properties[pos] = np;
                    continue;
                }
                if is_ref_obj && k == ref_key {
                    if let (Some(o), Some(b)) = (original, &before) {
                        if let Some(base_val) = b.properties.iter().find(|p| prop_key(o, p) == k).map(|p| &p.value) {
                            if let Some(merged_val) = merge_object_refs(o, Some(base_val), pkg, None, Some(&np.value)) {
                                np.value = merged_val;
                                out.merged.push(op.path.clone());
                            }
                        }
                    }
                }
                let at = match after.get(n).cloned().flatten() {
                    Some(a) => pt.properties.iter().position(|p| prop_key(pkg, p) == a).map(|x| x + 1).unwrap_or(pt.properties.len()),
                    None => 0,
                };
                pt.properties.insert(at, np);
            }
            let bytes = write_parsed(&Parsed::Object(pt), target_layout, target_none);
            ed.set_raw(t, bytes)?;
            continue;
        }
        // A whole object replaced over another delta's changes, or added by both.
        let is_ref_obj = is_object_referencer(db, &op.class);
        let mut prior_conflict: Option<(&'static str, Option<usize>)> = None;
        if let (Some(o), Some(op_paths)) = (original, &original_paths) {
            match op_paths.get(&op.path.to_ascii_lowercase()) {
                Some(&j) if o.export_data.get(j) != ed.pkg.export_data.get(t) => {
                    if is_ref_obj {
                        prior_conflict = Some(("replaced whole over another mod's changes", Some(j)));
                    } else {
                        out.conflicts.push(format!("{}: replaced whole over another mod's changes", op.path));
                    }
                }
                None if t < existing => {
                    if is_ref_obj {
                        prior_conflict = Some(("another mod adds it too", None));
                    } else {
                        out.conflicts.push(format!("{}: another mod adds it too", op.path));
                    }
                }
                _ => {}
            }
        }
        let me = mini.exports[k].clone();
        let mut table: Vec<PackageIndex> = [me.class, me.super_, me.outer, me.archetype].into_iter().map(|r| res.resolve(ed, &mut paths, r)).collect();
        // The cooker stores a class export's class (UClass) as a null index.
        if describe(&ed.pkg, table[0]) == "i|core|class|core.class" {
            table[0] = PackageIndex::NONE;
        }
        {
            let e = ed.export_mut(t)?;
            e.class = table[0];
            e.super_ = table[1];
            e.outer = table[2];
            e.archetype = table[3];
            e.object_flags = me.object_flags;
            e.export_flags = me.export_flags;
            e.generation_net_object_count = me.generation_net_object_count.clone();
            e.package_guid = me.package_guid;
            e.package_flags = me.package_flags;
        }
        // A shared payload: its own one-export package and reference list.
        let shared_unit = match &op.shared {
            Some(hash) => {
                let bytes = delta.shared_object(hash).map_err(|e| Error::Format(format!("{}: {e}", op.path)))?;
                // The payload is read where it is, not copied out first.
                let mut tiny = Package::parse_unloaded(&bytes)?;
                if tiny.was_compressed {
                    tiny = Package::parse(&bytes)?;
                }
                let trefs: Vec<Value> = delta.header["ops"]
                    .as_array()
                    .and_then(|a| a.iter().find(|o| o["shared"]["hash"].as_str() == Some(hash.as_str())))
                    .and_then(|o| o["shared"]["refs"].as_array().cloned())
                    .unwrap_or_default();
                Some((tiny, trefs, bytes))
            }
            None => None,
        };
        struct Remap<'s, 'r, 'e> {
            res: &'s mut Resolver<'r>,
            ed: &'s mut Editor<'e>,
            paths: &'s mut HashMap<String, usize>,
            names: HashMap<u32, u32>,
        }
        impl Visitor for Remap<'_, '_, '_> {
            fn name(&mut self, n: &mut FName) {
                let mini = self.res.mini;
                let idx = *self.names.entry(n.index).or_insert_with(|| self.ed.pkg.intern_name(mini.name_str(n.index)));
                n.index = idx;
            }
            fn index(&mut self, i: &mut PackageIndex) {
                *i = self.res.resolve(self.ed, self.paths, *i);
            }
        }
        let bytes = {
            let mut parsed = match &shared_unit {
                Some((tiny, trefs, bytes)) => {
                    let self_of: HashMap<usize, usize> = HashMap::from([(0, t)]);
                    let mut tres = Resolver { mini: tiny, refs: trefs, target_of: &self_of, memo: HashMap::new(), warnings: Vec::new() };
                    let data = match tiny.export_data.first() {
                        Some(d) => d.as_slice(),
                        None => tiny.exports.first().and_then(|e| bytes.get(e.serial_offset.max(0) as usize..)?.get(..e.serial_size.max(0) as usize)).unwrap_or(&[]),
                    };
                    let mut p = parse_export(db, tiny, mini_layout, 0, data);
                    if !cache_names {
                        cache_as_raw(&mut p);
                    }
                    ensure_decoded(&p, tiny, &op.path)?;
                    let mut remap = Remap { res: &mut tres, ed, paths: &mut paths, names: HashMap::new() };
                    for problem in visit_parsed(&mut p, Some(none_name(tiny).index), &mut remap) {
                        out.warnings.push(format!("{}: {problem}", op.path));
                    }
                    out.warnings.append(&mut tres.warnings);
                    (p, data.len() + 64)
                }
                None => {
                    let streamed = op.stream.and_then(|(s, o, n)| delta.streams.get(s)?.get(o..o + n));
                    let data = from_data.as_deref().or(streamed).unwrap_or_else(|| mini.export_data.get(k).map(|d| d.as_slice()).unwrap_or(&[]));
                    let mut p = parse_export(db, &mini, mini_layout, k, data);
                    if !cache_names {
                        cache_as_raw(&mut p);
                    }
                    ensure_decoded(&p, &mini, &op.path)?;
                    let mut remap = Remap { res: &mut res, ed, paths: &mut paths, names: HashMap::new() };
                    for problem in visit_parsed(&mut p, Some(mini_none.index), &mut remap) {
                        out.warnings.push(format!("{}: {problem}", op.path));
                    }
                    (p, data.len() + 64)
                }
            };
            if let Some((reason, orig_j)) = prior_conflict {
                let mut merged_ok = false;
                if let (Some(o), Parsed::Object(mod_obj)) = (original, &mut parsed.0) {
                    let cur_data = ed.pkg.export_data.get(t).cloned().unwrap_or_default();
                    if let Parsed::Object(cur_obj) = parse_export(db, &ed.pkg, target_layout, t, &cur_data) {
                        let base_obj = orig_j.and_then(|j| match parse_export(db, o, package_layout(o), j, o.export_data.get(j)?) {
                            Parsed::Object(x) => Some(x),
                            _ => None,
                        });
                        if object_without_referenced_objects(&ed.pkg, target_layout, &cur_obj) == object_without_referenced_objects(&ed.pkg, target_layout, mod_obj) {
                            let ref_key = (REFERENCED_OBJECTS_KEY.to_string(), 0);
                            let base_val = base_obj.as_ref().and_then(|b| b.properties.iter().find(|p| prop_key(o, p) == ref_key).map(|p| &p.value));
                            let cur_val = cur_obj.properties.iter().find(|p| prop_key(&ed.pkg, p) == ref_key).map(|p| &p.value);
                            let mod_val = mod_obj.properties.iter().find(|p| prop_key(&ed.pkg, p) == ref_key).map(|p| &p.value);
                            if let Some(merged_val) = merge_object_refs(o, base_val, &ed.pkg, cur_val, mod_val) {
                                let keep = matches!(&merged_val, crate::value::Value::Array(items) if !items.is_empty());
                                if let Some(pos) = mod_obj.properties.iter().position(|p| prop_key(&ed.pkg, p) == ref_key) {
                                    if keep {
                                        mod_obj.properties[pos].value = merged_val;
                                    } else {
                                        mod_obj.properties.remove(pos);
                                    }
                                } else if keep {
                                    if let Some(mut cur_prop) = cur_obj.properties.iter().find(|p| prop_key(&ed.pkg, p) == ref_key).cloned() {
                                        cur_prop.value = merged_val;
                                        mod_obj.properties.push(cur_prop);
                                    }
                                }
                                out.merged.push(op.path.clone());
                                if op.op == "set" {
                                    if let (Some(base_hash), Some(j)) = (&op.base, orig_j) {
                                        if canonical(db, o, package_layout(o), j).is_some_and(|h| hex(&h) == *base_hash) {
                                            out.drift.retain(|d| d != &op.path);
                                        }
                                    }
                                }
                                merged_ok = true;
                            }
                        }
                    }
                }
                if !merged_ok {
                    out.conflicts.push(format!("{}: {reason}", op.path));
                }
            }
            write_parsed_sized(&parsed.0, target_layout, target_none, parsed.1)
        };
        ed.set_raw(t, bytes)?;
    }
    out.warnings.append(&mut res.warnings);
    Ok(out)
}

/// Objects two deltas both touch (lower-case paths): what the launcher
/// reports as a conflict.
pub fn overlap(a: &Delta, b: &Delta) -> Vec<String> {
    let keys: HashSet<String> = a.ops().into_iter().map(|o| o.path.to_ascii_lowercase()).collect();
    let mut out: Vec<String> = b.ops().into_iter().map(|o| o.path.to_ascii_lowercase()).filter(|p| keys.contains(p)).collect();
    out.sort();
    out.dedup();
    out
}

/// Every object path of `result` whose canonical form differs from
/// `expected`'s, plus objects one has and the other lacks: the round-trip
/// check (`apply(create(base, edited), base)` must equal `edited`).
pub fn compare(db: &ClassDb, expected: &Package, result: &Package) -> Vec<String> {
    let (le, lr) = (package_layout(expected), package_layout(result));
    let pe = path_index(expected);
    let pr = path_index(result);
    let mut diffs = Vec::new();
    for (path, &i) in &pe {
        match pr.get(path) {
            None => diffs.push(format!("{path}: missing from the result")),
            Some(&j) => {
                if canonical(db, expected, le, i) != canonical(db, result, lr, j) {
                    diffs.push(format!("{path}: differs"));
                }
            }
        }
    }
    for path in pr.keys() {
        if !pe.contains_key(path) {
            diffs.push(format!("{path}: unexpected in the result"));
        }
    }
    diffs.sort();
    diffs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta_with(hash: &str, blob: &[u8]) -> Delta {
        let header = json!({ "format": "tdelta", "kind": "upk", "target": "ChaosGame/CookedPCConsole/A.upk", "refs": [], "ops": [
            { "op": "set", "path": "a.mesh", "class": "SkeletalMesh", "export": 0, "shared": { "hash": hash, "refs": [] } },
        ] });
        Delta { header, image: vec![1, 2, 3], shared: BTreeMap::from([(hash.to_string(), blob.to_vec())]), ..Default::default() }
    }

    #[test]
    fn plain_deltas_stay_version_1() {
        let d = Delta { header: json!({ "ops": [{ "op": "set", "path": "a", "class": "Texture2D", "export": 0 }] }), image: vec![9], ..Default::default() };
        let bytes = d.to_bytes();
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 1);
        assert_eq!(Delta::from_bytes(&bytes).unwrap().image, vec![9]);
    }

    #[test]
    fn compression_round_trips() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let packed = pack(&data);
        assert!(packed.len() < data.len() / 10 && packed.starts_with(XZ_MAGIC));
        assert_eq!(unpack(&packed).unwrap(), data);
        // Not worth it: kept as it is.
        assert_eq!(pack(b"abc"), b"abc".to_vec());
        // The fast mode (zstd) reads back the same way.
        let fast = pack_with(&data, Compression::Fast);
        assert!(fast.starts_with(ZSTD_MAGIC) && fast.len() < data.len() / 10);
        assert_eq!(unpack(&fast).unwrap(), data);
        assert_eq!(pack_all_with(&[(&data[..], Compression::Fast), (&data[..], Compression::Small)]).iter().map(|p| unpack(p).unwrap()).collect::<Vec<_>>(), vec![data.clone(), data.clone()]);
        // Against a base: only the difference costs.
        let mut edited = data.clone();
        edited[1000..1100].fill(7);
        let z = pack_from(&data, &edited).unwrap();
        assert!(z.len() < 1000);
        assert_eq!(unpack_from(&data, &z, edited.len()).unwrap(), edited);
    }

    #[test]
    fn large_bases_are_found_by_the_quick_pass() {
        // A big object changed in one place (a 7 MB movie): the level-9
        // decision pass must see the whole base, not decide it is not worth it.
        let mut x = 0x2545_f491_u32;
        let base: Vec<u8> = (0..8 << 20).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
        let mut edited = base.clone();
        edited[5_000_000..5_002_000].fill(1);
        assert!(worth_from(&base, &edited));
        let z = pack_from_level(&base, &edited, 9).unwrap();
        assert!(z.len() < 20_000, "{} bytes", z.len());
        assert_eq!(unpack_from(&base, &z, edited.len()).unwrap(), edited);
    }

    #[test]
    fn patch_from_deltas_say_version_3() {
        let ops = |patch: bool| {
            let mut op = json!({ "op": "set", "path": "home.home", "class": "SwfMovie", "export": 0, "from": { "hash": "00", "size": 3 } });
            if patch {
                op["op"] = json!("patch");
                op["patch"] = json!({ "remove": [], "after": [] });
            }
            json!({ "ops": [op] })
        };
        for (patch, version) in [(false, 2), (true, PATCH_FROM)] {
            let d = Delta { header: ops(patch), image: vec![9], from: BTreeMap::from([(0, vec![1, 2, 3])]), ..Default::default() };
            let bytes = d.to_bytes();
            assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), version);
            let back = Delta::from_bytes(&bytes).unwrap();
            assert_eq!((back.header["version"].as_u64(), back.from.get(&0)), (Some(version as u64), Some(&vec![1, 2, 3])));
        }
    }

    #[test]
    fn shared_objects_embed_or_live_in_shared_folder() {
        let blob = b"mesh bytes".to_vec();
        let hash = hex(&Sha256::digest(&blob));
        let d = delta_with(&hash, &blob);

        // Embedded: one self-contained version 2 file.
        let embedded = Delta::from_bytes(&d.to_bytes()).unwrap();
        assert_eq!(embedded.shared.get(&hash), Some(&blob));

        // External: the delta under deltas/…, the object file in the mod's shared/.
        let root = std::env::temp_dir().join(format!("tdelta-shared-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let deltas = root.join("deltas").join("ChaosGame").join("CookedPCConsole");
        std::fs::create_dir_all(&deltas).unwrap();
        let file = deltas.join("A.upk.tdelta");
        d.write_shared(&file, root.join("shared")).unwrap();
        assert!(root.join("shared").join(format!("{hash}.{SHARED_EXT}")).is_file());
        assert!(Delta::from_bytes(&std::fs::read(&file).unwrap()).unwrap().shared.is_empty());
        let read = Delta::read(&file).unwrap();
        assert_eq!(read.shared.get(&hash), Some(&blob));

        // A tampered object file is refused.
        std::fs::write(root.join("shared").join(format!("{hash}.{SHARED_EXT}")), b"other").unwrap();
        assert!(Delta::read(&file).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn make_ref_pkg(names: &[&str]) -> (Package, Vec<PackageIndex>) {
        let mut pkg = Package::default();
        pkg.intern_name("None");
        let core = pkg.add_import("Core", "Package", PackageIndex::NONE, "Core");
        let tex_class = pkg.add_import("Engine", "Class", core, "Texture2D");
        let mut indices = Vec::new();
        for name in names {
            let e = ObjectExport {
                object_name: pkg.intern_fname(name),
                class: tex_class,
                ..Default::default()
            };
            indices.push(pkg.add_export(e, vec![1]));
        }
        (pkg, indices)
    }

    fn ref_array(indices: &[PackageIndex]) -> crate::value::Value {
        crate::value::Value::Array(indices.iter().copied().map(crate::value::Value::Object).collect())
    }

    fn unwrap_refs(v: &crate::value::Value) -> Vec<PackageIndex> {
        object_ref_indices(v).expect("object reference array")
    }

    #[test]
    fn object_referencer_merge_combines_additions_in_either_order() {
        let (base_pkg, base_ids) = make_ref_pkg(&["BaseA", "BaseB"]);
        let base_val = ref_array(&[base_ids[0], base_ids[1]]);

        // Mod 1 adds Mod1Tex; Mod 2 adds Mod2Tex.
        let (mut pkg, ids) = make_ref_pkg(&["BaseA", "BaseB", "Mod1Tex", "Mod2Tex"]);
        let mod1_val = ref_array(&[ids[0], ids[1], ids[2]]);
        let mod2_val = ref_array(&[ids[0], ids[1], ids[3]]);

        let merged_12 = merge_object_refs(&base_pkg, Some(&base_val), &pkg, Some(&mod1_val), Some(&mod2_val)).unwrap();
        assert_eq!(unwrap_refs(&merged_12), vec![ids[0], ids[1], ids[2], ids[3]]);

        let merged_21 = merge_object_refs(&base_pkg, Some(&base_val), &pkg, Some(&mod2_val), Some(&mod1_val)).unwrap();
        assert_eq!(unwrap_refs(&merged_21), vec![ids[0], ids[1], ids[3], ids[2]]);

        // Same-array check ignores package identity and compares descriptors.
        assert!(same_ref_array(&base_pkg, Some(&base_val), &pkg, Some(&ref_array(&[ids[0], ids[1]]))));
        assert!(!same_ref_array(&base_pkg, Some(&base_val), &pkg, Some(&mod1_val)));

        // Non-ObjectReferencer class check.
        let db = ClassDb::new();
        assert!(is_object_referencer(&db, "ObjectReferencer"));
        assert!(is_object_referencer(&db, "objectreferencer"));
        assert!(!is_object_referencer(&db, "Texture2D"));

        // Make sure unused mut warning doesn't trigger; also test deleting an export becomes a placeholder.
        pkg.exports[ids[1].export_index().unwrap()].class = PackageIndex::NONE;
        pkg.exports[ids[1].export_index().unwrap()].object_name = none_name(&pkg);
        pkg.export_data[ids[1].export_index().unwrap()].clear();
        let after_del = merge_object_refs(&base_pkg, Some(&base_val), &pkg, Some(&merged_12), Some(&mod2_val)).unwrap();
        assert_eq!(unwrap_refs(&after_del), vec![ids[0], ids[2], ids[3]]);
    }

    #[test]
    fn object_referencer_merge_3way_preserves_removal_and_deduplicates() {
        let (base_pkg, base_ids) = make_ref_pkg(&["A", "B", "C"]);
        let base_val = ref_array(&[base_ids[0], base_ids[1], base_ids[2]]);

        let (pkg, ids) = make_ref_pkg(&["A", "B", "C", "SharedNew", "OnlyMod2", "OnlyMod3"]);
        // Mod 1 removes B and adds SharedNew.
        let after_mod1 = ref_array(&[ids[0], ids[2], ids[3]]);
        // Mod 2 keeps A,B,C and adds SharedNew + OnlyMod2.
        let mod2 = ref_array(&[ids[0], ids[1], ids[2], ids[3], ids[4]]);
        let after_mod2 = merge_object_refs(&base_pkg, Some(&base_val), &pkg, Some(&after_mod1), Some(&mod2)).unwrap();
        assert_eq!(unwrap_refs(&after_mod2), vec![ids[0], ids[2], ids[3], ids[4]]);

        // Mod 3 removes C and adds OnlyMod3.
        let mod3 = ref_array(&[ids[0], ids[1], ids[5]]);
        let after_mod3 = merge_object_refs(&base_pkg, Some(&base_val), &pkg, Some(&after_mod2), Some(&mod3)).unwrap();
        assert_eq!(unwrap_refs(&after_mod3), vec![ids[0], ids[3], ids[4], ids[5]]);
    }

    #[test]
    fn object_referencer_merge_handles_omitted_base_and_null_entries() {
        let (base_pkg, _) = make_ref_pkg(&[]);
        let (pkg, ids) = make_ref_pkg(&["New1", "New2"]);
        let cur = ref_array(&[PackageIndex::NONE, ids[0]]);
        let inc = ref_array(&[ids[1], ids[0]]);
        let merged = merge_object_refs(&base_pkg, None, &pkg, Some(&cur), Some(&inc)).unwrap();
        assert_eq!(unwrap_refs(&merged), vec![PackageIndex::NONE, ids[0], ids[1]]);

        // Removing the property when another mod added refs keeps the other mod's refs.
        let kept = merge_object_refs(&base_pkg, None, &pkg, Some(&ref_array(&[ids[0]])), None).unwrap();
        assert_eq!(unwrap_refs(&kept), vec![ids[0]]);
    }
}
