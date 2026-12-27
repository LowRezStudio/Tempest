//! Tempest V3 runtime modloader manifest generation and custom format resolution.
//!
//! Instead of overwriting game files on disk, `upk v3 resolve <plan.json>` builds
//! a manifest (`<v3Dir>/manifest.json`) mapping game-relative virtual paths to
//! their resolved targets:
//!
//! - Whole-file replacements and newly added files point directly to the shared
//!   mod store (zero copy).
//! - `.upk` / `.u` / `.umap` deltas (`.tdelta`) compose over the pristine game
//!   file (or base whole-file override) into the shared content-addressed cache
//!   (`cacheDir/<h[..2]>/<h[..16]>/<filename>`), merging SWF movies and
//!   `ObjectReferencer` (`RefPackageReferencer*`, etc.) `ReferencedObjects`
//!   arrays cleanly across mods.
//! - `.dat` marshal row deltas compose via [`crate::mcts::delta`].
//! - `.pck` Wwise soundbank deltas compose via [`crate::wwise::delta`].
//! - `.ini` config files merge using UE3 `+` / `-` / `!` / override semantics,
//!   preserving the base file's encoding (UTF-16LE/UTF-8/BOM) and line endings.
//! - UE3 localization files (`.int`, `.fra`, `.esn`, `.pol`, `.rus`, `.deu`,
//!   `.ita`, `.jpn`, `.kor`, `.ptb`, `.chn`, `.cht`, `.tur`, `.loc`) auto-detect
//!   UTF-16LE BOM vs UTF-8 and compose cleanly in install order.
//! - JSON merge patches (`.jsonpatch` or `deltas/<path>.json`, or stacked
//!   `.json` overrides) apply RFC 7396 merge patch semantics.
//!
//! Incremental caching in `<v3Dir>/state.json` avoids rebuilding unchanged
//! targets (and skips loading [`ClassDb`] when no UPK delta job needs work).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::UNIX_EPOCH;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tempest_upk::io::Result as UpkResult;

use crate::delta::{apply_with, Applied, Delta, Phase, SharedPrefetch};
use crate::edit::Editor;
use crate::mcts::{delta as mdelta, parse_obscured, write_obscured, Tokens};
use crate::reflect::ClassDb;
use crate::wwise::{akpk::Package as WwisePackage, delta as wdelta};

/// Bump when any resolver's output changes for the same inputs.
pub const BUILDER_VERSION: u32 = 2;

/// UE3 localization file extensions supported by the `loc` resolver.
pub const LOC_EXTENSIONS: &[&str] = &[
    "int", "fra", "esn", "pol", "rus", "deu", "ita", "jpn", "kor", "ptb", "chn", "cht", "tur",
    "loc",
];

/// Input plan entry kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Delta,
    Ini,
    Loc,
    JsonPatch,
}

impl EntryKind {
    fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "file" => Some(Self::File),
            "delta" => Some(Self::Delta),
            "ini" => Some(Self::Ini),
            "loc" => Some(Self::Loc),
            "json-patch" | "jsonpatch" => Some(Self::JsonPatch),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Delta => "delta",
            Self::Ini => "ini",
            Self::Loc => "loc",
            Self::JsonPatch => "json-patch",
        }
    }
}

/// Summary returned by [`resolve`].
#[derive(Clone, Debug, Default)]
pub struct ResolveSummary {
    pub manifest_path: PathBuf,
    pub total: usize,
    pub rebuilt: usize,
    pub cached: usize,
    pub passthrough: usize,
    pub removed: usize,
    pub errors: usize,
}

#[derive(Clone, Debug)]
struct GroupEntry {
    mod_id: String,
    kind: EntryKind,
    source: PathBuf,
}

#[derive(Clone, Debug)]
struct TargetGroup {
    /// Game-relative path with `/` separators (preserving canonical casing).
    virtual_path: String,
    entries: Vec<GroupEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified_nanos: u128,
    hash: String,
}

#[derive(Clone, Debug)]
struct CachedTarget {
    builder_version: u32,
    resolver: String,
    stack_hash: String,
    output_hash: String,
    output_path: String,
    stamps: HashMap<String, FileStamp>,
}

/// Normalize a relative path to forward slashes without leading `./` or `/`.
pub fn normalize_virtual(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    parts.join("/")
}

/// Returns `true` if `path` has a UE3 localization file extension.
pub fn is_loc_extension(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    ext.is_some_and(|e| LOC_EXTENSIONS.contains(&e.as_str()))
}

fn extension_lower(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Caches case-insensitive directory lookups so large folders (like
/// `CookedPCConsole`) are scanned at most once per `resolve()` call.
type DirCaseCache = HashMap<PathBuf, HashMap<String, String>>;

/// Resolve a case-insensitive relative path inside `root` to its on-disk casing
/// when present, caching each directory listing in `cache`.
fn canonical_game_path_cached(
    cache: &mut DirCaseCache,
    root: &Path,
    relative: &str,
) -> (String, PathBuf) {
    let parts: Vec<&str> = relative.split('/').filter(|s| !s.is_empty()).collect();
    let mut cur = root.to_path_buf();
    let mut out_parts = Vec::with_capacity(parts.len());
    let mut exists = cur.is_dir();
    for part in parts {
        let mut chosen = part.to_string();
        if exists && part != "." && part != ".." {
            let exact = cur.join(part);
            if !exact.exists() {
                let entries = cache.entry(cur.clone()).or_insert_with(|| {
                    let mut map = HashMap::new();
                    if let Ok(rd) = std::fs::read_dir(&cur) {
                        for e in rd.flatten() {
                            let name = e.file_name().to_string_lossy().to_string();
                            map.entry(name.to_ascii_lowercase()).or_insert(name);
                        }
                    }
                    map
                });
                if let Some(found) = entries.get(&part.to_ascii_lowercase()) {
                    chosen = found.clone();
                }
            }
        }
        cur.push(&chosen);
        exists = exists && cur.is_dir();
        out_parts.push(chosen);
    }
    (out_parts.join("/"), cur)
}

#[derive(Clone, Debug)]
struct AdoptedDelta {
    source: String,
    len: u64,
    hash: String,
}

#[derive(Clone, Debug)]
struct AdoptedTarget {
    resolver: String,
    base_len: u64,
    base_hash: String,
    out_len: u64,
    out_hash: String,
    source_path: Option<PathBuf>,
    deltas: Vec<AdoptedDelta>,
}

fn parse_adopted(plan: &Value) -> HashMap<String, AdoptedTarget> {
    let mut out = HashMap::new();
    let Some(map) = plan.get("adopted").and_then(|v| v.as_object()) else {
        return out;
    };
    for (k, v) in map {
        let Some(obj) = v.as_object() else { continue };
        let (Some(resolver), Some(base_len), Some(base_hash), Some(out_len), Some(out_hash)) = (
            obj.get("resolver").and_then(|x| x.as_str()),
            obj.get("baseLen").and_then(|x| x.as_u64()),
            obj.get("baseHash").and_then(|x| x.as_str()),
            obj.get("outLen").and_then(|x| x.as_u64()),
            obj.get("outHash").and_then(|x| x.as_str()),
        ) else {
            continue;
        };
        let source_path = obj
            .get("sourcePath")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut deltas = Vec::new();
        let mut ok = true;
        if let Some(arr) = obj.get("deltas").and_then(|x| x.as_array()) {
            for item in arr {
                if let (Some(src), Some(len), Some(hash)) = (
                    item.get("source").and_then(|x| x.as_str()),
                    item.get("len").and_then(|x| x.as_u64()),
                    item.get("hash").and_then(|x| x.as_str()),
                ) {
                    deltas.push(AdoptedDelta {
                        source: src.to_string(),
                        len,
                        hash: hash.to_string(),
                    });
                } else {
                    ok = false;
                    break;
                }
            }
        }
        if ok && !base_hash.is_empty() && !out_hash.is_empty() {
            out.insert(
                normalize_virtual(k).to_ascii_lowercase(),
                AdoptedTarget {
                    resolver: resolver.to_string(),
                    base_len,
                    base_hash: base_hash.to_string(),
                    out_len,
                    out_hash: out_hash.to_string(),
                    source_path,
                    deltas,
                },
            );
        }
    }
    out
}

fn output_path_for(
    out_root: &Path,
    virtual_path: &str,
    stack_hash: &str,
    use_content_addressed: bool,
) -> PathBuf {
    if use_content_addressed && stack_hash.len() >= 16 {
        let file_name = Path::new(virtual_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("output.bin");
        out_root
            .join(&stack_hash[..2])
            .join(&stack_hash[..16])
            .join(file_name)
    } else {
        out_root.join(virtual_path)
    }
}

fn move_file_into_place(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst).map_err(|e| format!("copy {} -> {}: {e}", src.display(), dst.display()))?;
    let _ = std::fs::remove_file(src);
    Ok(())
}

fn unique_tmp_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!(
        ".{fname}.{}.{seq}.tempest-v3-tmp",
        std::process::id()
    ))
}

fn paths_match(a: &Path, b: &str) -> bool {
    let a_str = a.to_string_lossy();
    if a_str == b || a_str.replace('\\', "/").eq_ignore_ascii_case(&b.replace('\\', "/")) {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    let tmp = unique_tmp_path(path);
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename {} -> {}: {e}", tmp.display(), path.display())
    })
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex_lower(&h.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

fn file_meta_stamp(path: &Path) -> Result<(u64, u128), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Ok((meta.len(), modified))
}

fn stamp_file_with_cache(
    path: &Path,
    previous: Option<&HashMap<String, FileStamp>>,
    fresh: &HashMap<PathBuf, Result<FileStamp, String>>,
    out_stamps: &mut HashMap<String, FileStamp>,
) -> Result<String, String> {
    let key = path.to_string_lossy().to_string();
    if let Ok((len, modified_nanos)) = file_meta_stamp(path) {
        if let Some(prev) = previous.and_then(|m| m.get(&key)) {
            if prev.len == len && prev.modified_nanos == modified_nanos && !prev.hash.is_empty() {
                out_stamps.insert(key, prev.clone());
                return Ok(prev.hash.clone());
            }
        }
    }
    if let Some(res) = fresh.get(path) {
        let stamp = res.clone()?;
        let hash = stamp.hash.clone();
        out_stamps.insert(key, stamp);
        return Ok(hash);
    }
    stamp_file(path, previous, out_stamps)
}

fn has_valid_stamp(path: &Path, previous: Option<&HashMap<String, FileStamp>>) -> bool {
    let Some(prev_map) = previous else {
        return false;
    };
    let key = path.to_string_lossy().to_string();
    let Some(prev) = prev_map.get(&key) else {
        return false;
    };
    if prev.hash.is_empty() {
        return false;
    }
    file_meta_stamp(path).is_ok_and(|(len, modified_nanos)| {
        prev.len == len && prev.modified_nanos == modified_nanos
    })
}

fn stamp_file(
    path: &Path,
    previous: Option<&HashMap<String, FileStamp>>,
    out_stamps: &mut HashMap<String, FileStamp>,
) -> Result<String, String> {
    let key = path.to_string_lossy().to_string();
    let (len, modified_nanos) = file_meta_stamp(path)?;
    if let Some(prev) = previous.and_then(|m| m.get(&key)) {
        if prev.len == len && prev.modified_nanos == modified_nanos && !prev.hash.is_empty() {
            out_stamps.insert(key, prev.clone());
            return Ok(prev.hash.clone());
        }
    }
    let hash = sha256_file(path)?;
    out_stamps.insert(
        key,
        FileStamp {
            len,
            modified_nanos,
            hash: hash.clone(),
        },
    );
    Ok(hash)
}

fn load_state(state_path: &Path) -> HashMap<String, CachedTarget> {
    let mut out = HashMap::new();
    let Ok(bytes) = std::fs::read(state_path) else {
        return out;
    };
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return out;
    };
    let Some(targets) = val.get("targets").and_then(|v| v.as_object()) else {
        return out;
    };
    for (k, v) in targets {
        let Some(obj) = v.as_object() else { continue };
        let mut stamps = HashMap::new();
        if let Some(sm) = obj.get("stamps").and_then(|s| s.as_object()) {
            for (sk, sv) in sm {
                if let (Some(len), Some(modified_str), Some(hash)) = (
                    sv.get("len").and_then(|x| x.as_u64()),
                    sv.get("modifiedNanos").and_then(|x| x.as_str()),
                    sv.get("hash").and_then(|x| x.as_str()),
                ) {
                    if let Ok(modified_nanos) = modified_str.parse::<u128>() {
                        stamps.insert(
                            sk.clone(),
                            FileStamp {
                                len,
                                modified_nanos,
                                hash: hash.to_string(),
                            },
                        );
                    }
                }
            }
        }
        out.insert(
            k.to_ascii_lowercase(),
            CachedTarget {
                builder_version: obj
                    .get("builderVersion")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0) as u32,
                resolver: obj
                    .get("resolver")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                stack_hash: obj
                    .get("stackHash")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                output_hash: obj
                    .get("outputHash")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                output_path: obj
                    .get("outputPath")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                stamps,
            },
        );
    }
    out
}

fn save_state(state_path: &Path, state: &HashMap<String, CachedTarget>) -> Result<(), String> {
    let mut targets = Map::new();
    let mut keys: Vec<&String> = state.keys().collect();
    keys.sort();
    for k in keys {
        let entry = &state[k];
        let mut stamps_obj = Map::new();
        let mut skeys: Vec<&String> = entry.stamps.keys().collect();
        skeys.sort();
        for sk in skeys {
            let st = &entry.stamps[sk];
            stamps_obj.insert(
                sk.clone(),
                json!({
                    "len": st.len,
                    "modifiedNanos": st.modified_nanos.to_string(),
                    "hash": st.hash,
                }),
            );
        }
        targets.insert(
            k.clone(),
            json!({
                "builderVersion": entry.builder_version,
                "resolver": entry.resolver,
                "stackHash": entry.stack_hash,
                "outputHash": entry.output_hash,
                "outputPath": entry.output_path,
                "stamps": stamps_obj,
            }),
        );
    }
    let doc = json!({
        "version": 1,
        "targets": targets,
    });
    let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    write_atomic(state_path, &bytes)
}

// ---------------------------------------------------------------------------
// Text encoding & UE3 INI / Localization merge
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16LeBom,
}

#[derive(Clone, Debug)]
struct DecodedText {
    text: String,
    encoding: TextEncoding,
    crlf: bool,
}

fn decode_text(bytes: &[u8]) -> DecodedText {
    let (text, encoding) = if bytes.starts_with(&[0xFF, 0xFE]) {
        let body = &bytes[2..];
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        (String::from_utf16_lossy(&units), TextEncoding::Utf16LeBom)
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let s = std::str::from_utf8(&bytes[3..])
            .map(String::from)
            .unwrap_or_else(|_| bytes[3..].iter().map(|&b| b as char).collect());
        (s, TextEncoding::Utf8Bom)
    } else {
        let s = std::str::from_utf8(bytes)
            .map(String::from)
            .unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect());
        (s, TextEncoding::Utf8)
    };
    let crlf = text.contains("\r\n");
    DecodedText {
        text,
        encoding,
        crlf,
    }
}

fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(3 + text.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(text.as_bytes());
            out
        }
        TextEncoding::Utf16LeBom => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IniLineKind {
    Blank,
    Comment,
    Section,
    Entry,
}

#[derive(Clone, Debug)]
struct IniLine {
    kind: IniLineKind,
    raw: String,
    section: Option<String>,
    key: Option<String>,
    value: Option<String>,
    prefix: Option<char>,
}

fn first_value(value: &str) -> &str {
    match value.find(';') {
        Some(idx) => value[..idx].trim(),
        None => value.trim(),
    }
}

fn values_equal(a: Option<&str>, b: &str) -> bool {
    match a {
        Some(av) => {
            let fa = first_value(av);
            let fb = first_value(b);
            fa == fb
        }
        None => false,
    }
}

fn parse_ini_lines(text: &str) -> Vec<IniLine> {
    let mut lines = Vec::new();
    let mut current_section: Option<String> = None;
    for raw_line in text.split('\n') {
        let raw = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            lines.push(IniLine {
                kind: IniLineKind::Blank,
                raw: raw.to_string(),
                section: None,
                key: None,
                value: None,
                prefix: None,
            });
            continue;
        }
        if trimmed.starts_with(';') || trimmed.starts_with('#') {
            lines.push(IniLine {
                kind: IniLineKind::Comment,
                raw: raw.to_string(),
                section: None,
                key: None,
                value: None,
                prefix: None,
            });
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            let sec = trimmed[1..trimmed.len() - 1].trim().to_string();
            current_section = Some(sec.clone());
            lines.push(IniLine {
                kind: IniLineKind::Section,
                raw: raw.to_string(),
                section: Some(sec),
                key: None,
                value: None,
                prefix: None,
            });
            continue;
        }
        if let Some(eq_idx) = trimmed.find('=') {
            let full_key = trimmed[..eq_idx].trim();
            if !full_key.is_empty() {
                let val = trimmed[eq_idx + 1..].trim();
                let (prefix, key) = if let Some(first) = full_key.chars().next() {
                    if matches!(first, '+' | '-' | '!') {
                        (Some(first), full_key[first.len_utf8()..].trim())
                    } else {
                        (None, full_key)
                    }
                } else {
                    (None, full_key)
                };
                lines.push(IniLine {
                    kind: IniLineKind::Entry,
                    raw: raw.to_string(),
                    section: current_section.clone(),
                    key: Some(key.to_string()),
                    value: Some(val.to_string()),
                    prefix,
                });
                continue;
            }
        } else if let Some(rest) = trimmed.strip_prefix('!') {
            let key = rest.trim();
            if !key.is_empty() {
                lines.push(IniLine {
                    kind: IniLineKind::Entry,
                    raw: raw.to_string(),
                    section: current_section.clone(),
                    key: Some(key.to_string()),
                    value: Some(String::new()),
                    prefix: Some('!'),
                });
                continue;
            }
        }
        lines.push(IniLine {
            kind: IniLineKind::Blank,
            raw: raw.to_string(),
            section: None,
            key: None,
            value: None,
            prefix: None,
        });
    }
    lines
}

fn section_range(lines: &[IniLine], section: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| {
        l.kind == IniLineKind::Section
            && l.section
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(section))
    })?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.kind == IniLineKind::Section)
        .map(|rel| start + 1 + rel)
        .unwrap_or(lines.len());
    Some((start, end))
}

fn get_or_create_section(lines: &mut Vec<IniLine>, section: &str) -> (usize, usize) {
    if let Some(r) = section_range(lines, section) {
        return r;
    }
    let start = lines.len();
    lines.push(IniLine {
        kind: IniLineKind::Section,
        raw: format!("[{section}]"),
        section: Some(section.to_string()),
        key: None,
        value: None,
        prefix: None,
    });
    (start, start + 1)
}

fn find_insert_index(lines: &[IniLine], start: usize, end: usize) -> usize {
    for i in (start + 1..end).rev() {
        if lines[i].kind == IniLineKind::Entry {
            return i + 1;
        }
    }
    start + 1
}

fn make_entry(section: &str, key: &str, value: &str, prefix: Option<char>) -> IniLine {
    let raw = match prefix {
        Some('!') if value.is_empty() => format!("!{key}"),
        Some(p) => format!("{p}{key}={value}"),
        None => format!("{key}={value}"),
    };
    IniLine {
        kind: IniLineKind::Entry,
        raw,
        section: Some(section.to_string()),
        key: Some(key.to_string()),
        value: Some(value.to_string()),
        prefix,
    }
}

fn apply_ini_patch(
    lines: &mut Vec<IniLine>,
    section: &str,
    prefix: Option<char>,
    key: &str,
    value: &str,
) {
    let (start, end) = get_or_create_section(lines, section);
    let insert_idx = find_insert_index(lines, start, end);
    match prefix {
        Some('+') => {
            let exists = lines[start + 1..end].iter().any(|l| {
                l.kind == IniLineKind::Entry
                    && l.key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(key))
                    && values_equal(l.value.as_deref(), value)
            });
            if !exists {
                lines.insert(insert_idx, make_entry(section, key, value, Some('+')));
            }
        }
        Some('-') => {
            let mut i = start + 1;
            let mut cur_end = end;
            while i < cur_end {
                let matches = lines[i].kind == IniLineKind::Entry
                    && lines[i]
                        .key
                        .as_deref()
                        .is_some_and(|k| k.eq_ignore_ascii_case(key))
                    && values_equal(lines[i].value.as_deref(), value);
                if matches {
                    lines.remove(i);
                    cur_end -= 1;
                } else {
                    i += 1;
                }
            }
        }
        Some('!') => {
            let mut i = start + 1;
            let mut cur_end = end;
            while i < cur_end {
                let matches = lines[i].kind == IniLineKind::Entry
                    && lines[i]
                        .key
                        .as_deref()
                        .is_some_and(|k| k.eq_ignore_ascii_case(key));
                if matches {
                    lines.remove(i);
                    cur_end -= 1;
                } else {
                    i += 1;
                }
            }
        }
        _ => {
            if let Some(rel) = lines[start + 1..end].iter().position(|l| {
                l.kind == IniLineKind::Entry
                    && l.key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(key))
            }) {
                let idx = start + 1 + rel;
                if lines[idx].prefix.is_none() && values_equal(lines[idx].value.as_deref(), value) {
                    return;
                }
                lines[idx] = make_entry(section, key, value, None);
            } else {
                lines.insert(insert_idx, make_entry(section, key, value, None));
            }
        }
    }
}

/// Merge UE3 INI/localization patch texts onto an optional base byte slice,
/// preserving base encoding (UTF-16LE BOM / UTF-8 BOM / UTF-8) and line endings.
pub fn merge_ini_bytes(base: Option<&[u8]>, patches: &[&[u8]]) -> Vec<u8> {
    let (mut lines, encoding, crlf) = if let Some(base_bytes) = base {
        let dec = decode_text(base_bytes);
        (parse_ini_lines(&dec.text), dec.encoding, dec.crlf)
    } else if let Some(first) = patches.first() {
        let dec = decode_text(first);
        (Vec::new(), dec.encoding, dec.crlf)
    } else {
        (Vec::new(), TextEncoding::Utf8, false)
    };

    for patch_bytes in patches {
        let dec = decode_text(patch_bytes);
        let patch_lines = parse_ini_lines(&dec.text);
        let mut cur_section: Option<String> = None;
        for line in patch_lines {
            match line.kind {
                IniLineKind::Section => {
                    cur_section = line.section;
                }
                IniLineKind::Entry => {
                    if let (Some(sec), Some(key)) = (&cur_section, &line.key) {
                        apply_ini_patch(
                            &mut lines,
                            sec,
                            line.prefix,
                            key,
                            line.value.as_deref().unwrap_or(""),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    let sep = if crlf { "\r\n" } else { "\n" };
    let rendered = lines
        .iter()
        .map(|l| l.raw.as_str())
        .collect::<Vec<_>>()
        .join(sep);
    encode_text(&rendered, encoding)
}

// ---------------------------------------------------------------------------
// RFC 7396 JSON Merge Patch
// ---------------------------------------------------------------------------

/// Apply an RFC 7396 JSON merge patch to `target` in place.
pub fn apply_json_merge_patch(target: &mut Value, patch: &Value) {
    if let Value::Object(patch_obj) = patch {
        if !target.is_object() {
            *target = Value::Object(Map::new());
        }
        let target_obj = target.as_object_mut().unwrap();
        for (k, v) in patch_obj {
            if v.is_null() {
                target_obj.remove(k);
            } else {
                let entry = target_obj.entry(k.clone()).or_insert(Value::Null);
                apply_json_merge_patch(entry, v);
            }
        }
    } else {
        *target = patch.clone();
    }
}

pub fn merge_json_bytes(base: Option<&[u8]>, patches: &[&[u8]]) -> Result<Vec<u8>, String> {
    let mut doc = if let Some(b) = base {
        serde_json::from_slice::<Value>(b).map_err(|e| format!("parse base JSON: {e}"))?
    } else {
        Value::Object(Map::new())
    };
    for p in patches {
        let patch_val =
            serde_json::from_slice::<Value>(p).map_err(|e| format!("parse JSON patch: {e}"))?;
        apply_json_merge_patch(&mut doc, &patch_val);
    }
    serde_json::to_vec_pretty(&doc).map_err(|e| format!("serialize JSON: {e}"))
}

// ---------------------------------------------------------------------------
// Shared UPK delta apply helper (used by `v3::resolve` and `upk delta batch`)
// ---------------------------------------------------------------------------

/// Apply deltas to a package file in order and write the result. A delta that
/// adds classes is applied in two passes, reloading the [`ClassDb`] in between
/// so objects of the new classes decode. `stage` receives `"open"`, `"apply"`,
/// and `"save"`.
pub fn apply_upk_deltas(
    db: &'static ClassDb,
    script_dir: &Path,
    target: &str,
    replaces: Option<&Path>,
    deltas: &[Delta],
    out: &str,
    stage: &mut dyn FnMut(&str),
) -> UpkResult<Applied> {
    let mut total = Applied::default();
    stage("open");
    let mut ed = Editor::open(db, target)?;
    let original = (deltas.len() > 1 || deltas.iter().any(|d| !d.from.is_empty()))
        .then(|| ed.pkg.clone());
    stage("apply");
    let name = ed.name.clone();
    let mut current_db = db;
    let target_abs = std::fs::canonicalize(target).unwrap_or_else(|_| PathBuf::from(target));
    let replaces_abs = replaces.and_then(|p| std::fs::canonicalize(p).ok());
    for d in deltas {
        let new_classes: Vec<String> = d
            .added_classes()
            .into_iter()
            .filter(|c| current_db.class(c).is_none())
            .collect();
        let merge = |total: &mut Applied, r: Applied| {
            total.added += r.added;
            total.replaced += r.replaced;
            total.deleted += r.deleted;
            total.drift.extend(r.drift);
            total.warnings.extend(r.warnings);
            total.conflicts.extend(r.conflicts);
            total.merged.extend(r.merged);
        };
        if new_classes.is_empty() {
            merge(
                &mut total,
                apply_with(current_db, &mut ed, d, Phase::All, original.as_ref())?,
            );
            continue;
        }
        eprintln!(
            "delta adds classes {}: applying script objects first",
            new_classes.join(", ")
        );
        merge(
            &mut total,
            apply_with(current_db, &mut ed, d, Phase::Script, original.as_ref())?,
        );
        let tmp =
            std::env::temp_dir().join(format!("tdelta-classes-{}-{name}.upk", std::process::id()));
        ed.save(&tmp)?;
        let files: Vec<PathBuf> = ClassDb::script_packages_in(script_dir)?
            .into_iter()
            .map(|p| match std::fs::canonicalize(&p) {
                Ok(c) if c == target_abs || Some(&c) == replaces_abs.as_ref() => tmp.clone(),
                _ => p,
            })
            .collect();
        let files = if files.contains(&tmp) {
            files
        } else {
            files.into_iter().chain(std::iter::once(tmp.clone())).collect()
        };
        let reloaded: &'static ClassDb = Box::leak(Box::new(ClassDb::load_files(&files)?));
        let _ = std::fs::remove_file(&tmp);
        ed.flush();
        let pkg = std::mem::take(&mut ed.pkg);
        current_db = reloaded;
        ed = Editor::from_package(current_db, name.clone(), pkg);
        merge(
            &mut total,
            apply_with(current_db, &mut ed, d, Phase::Objects, original.as_ref())?,
        );
    }
    if !out.is_empty() {
        stage("save");
        ed.save(out)?;
    }
    Ok(total)
}

// ---------------------------------------------------------------------------
// Resolver classification & execution
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ResolvedItem {
    virtual_path: String,
    target_path: PathBuf,
    resolver: &'static str,
    exists_in_game: bool,
    size: u64,
    mods: Vec<String>,
}

fn choose_resolver(virtual_path: &str, entries: &[GroupEntry], exists_in_game: bool) -> &'static str {
    let has_delta = entries.iter().any(|e| e.kind == EntryKind::Delta);
    let has_ini = entries.iter().any(|e| e.kind == EntryKind::Ini);
    let has_loc = entries.iter().any(|e| e.kind == EntryKind::Loc);
    let has_json_patch = entries.iter().any(|e| e.kind == EntryKind::JsonPatch);
    let ext = extension_lower(virtual_path);

    if has_delta {
        // A higher-priority whole-file override placed AFTER the last delta supersedes all earlier deltas.
        if entries.last().is_some_and(|e| e.kind == EntryKind::File) {
            return if exists_in_game { "replace" } else { "add" };
        }
        return match ext.as_str() {
            "dat" => "tdelta-dat",
            "pck" => "tdelta-pck",
            _ => "tdelta-upk",
        };
    }
    if has_ini || ext == "ini" {
        if !exists_in_game && entries.len() == 1 && entries[0].kind == EntryKind::File {
            return "add";
        }
        return "ini";
    }
    if has_loc || is_loc_extension(virtual_path) {
        if !exists_in_game && entries.len() == 1 && entries[0].kind == EntryKind::File {
            return "add";
        }
        return "loc";
    }
    if has_json_patch || (ext == "json" && entries.len() > 1) {
        return "json";
    }
    if exists_in_game {
        "replace"
    } else {
        "add"
    }
}

/// Remove files under `resolved_dir` not listed in `keep`, and remove empty
/// subdirectories. Returns the number of deleted files.
fn prune_resolved_dir(resolved_dir: &Path, keep: &HashSet<String>) -> usize {
    if !resolved_dir.is_dir() {
        return 0;
    }
    let mut removed = 0usize;
    let mut dirs_to_check = Vec::new();
    let mut stack = vec![resolved_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                dirs_to_check.push(p.clone());
                stack.push(p);
            } else {
                let norm = p.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
                if !keep.contains(&norm) && std::fs::remove_file(&p).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    dirs_to_check.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for dir in dirs_to_check {
        let _ = std::fs::remove_dir(&dir);
    }
    removed
}

fn load_class_db_with_overrides(
    script_dir: &Path,
    overrides: &HashMap<String, PathBuf>,
) -> Result<&'static ClassDb, Box<dyn std::error::Error>> {
    if overrides.is_empty() {
        return Ok(Box::leak(Box::new(ClassDb::load_dir(script_dir)?)));
    }
    let files: Vec<PathBuf> = ClassDb::script_packages_in(script_dir)?
        .into_iter()
        .map(|p| {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            overrides.get(&name).cloned().unwrap_or(p)
        })
        .collect();
    Ok(Box::leak(Box::new(ClassDb::load_files(&files)?)))
}

struct MaterializeJob {
    virtual_path: String,
    lower_key: String,
    resolver: &'static str,
    exists_in_game: bool,
    game_file: PathBuf,
    base_file: Option<PathBuf>,
    out_file: PathBuf,
    entries: Vec<GroupEntry>,
    mods: Vec<String>,
    stack_hash: String,
    stamps: HashMap<String, FileStamp>,
}

/// Resolve a V3 plan file, materialize any merged/delta outputs into
/// `<v3Dir>/resolved/`, prune stale outputs, and write `<v3Dir>/manifest.json`
/// and `<v3Dir>/state.json` atomically.
pub fn resolve(
    plan_path: &Path,
    emit: &mut (dyn FnMut(Value) + Send),
) -> Result<ResolveSummary, Box<dyn std::error::Error>> {
    let plan_bytes = std::fs::read(plan_path)?;
    let plan: Value = serde_json::from_slice(&plan_bytes)?;
    let game_root = PathBuf::from(
        plan.get("gameRoot")
            .and_then(|v| v.as_str())
            .ok_or("v3 plan missing gameRoot")?,
    );
    let v3_dir = PathBuf::from(
        plan.get("v3Dir")
            .and_then(|v| v.as_str())
            .ok_or("v3 plan missing v3Dir")?,
    );
    let parallel = plan
        .get("parallel")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(2)
        .clamp(1, 8);
    let shared_budget = plan
        .get("sharedBudget")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(1 << 30);

    let legacy_resolved_dir = v3_dir.join("resolved");
    let cache_dir_opt = plan
        .get("cacheDir")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let use_content_addressed = cache_dir_opt.is_some();
    let out_root = cache_dir_opt.unwrap_or_else(|| legacy_resolved_dir.clone());
    let state_path = v3_dir.join("state.json");
    let manifest_path = v3_dir.join("manifest.json");
    std::fs::create_dir_all(&v3_dir)?;
    if use_content_addressed {
        std::fs::create_dir_all(&out_root)?;
    }

    let mut dir_cache = DirCaseCache::new();
    let adopted = parse_adopted(&plan);

    let mut groups: BTreeMap<String, TargetGroup> = BTreeMap::new();
    if let Some(mods) = plan.get("mods").and_then(|v| v.as_array()) {
        for m in mods {
            let mod_id = m
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let Some(entries) = m.get("entries").and_then(|v| v.as_array()) else {
                continue;
            };
            for e in entries {
                let kind_str = e.get("kind").and_then(|v| v.as_str()).unwrap_or("file");
                let Some(kind) = EntryKind::parse(kind_str) else {
                    continue;
                };
                let target_raw = e.get("target").and_then(|v| v.as_str()).unwrap_or("");
                let norm = normalize_virtual(target_raw);
                if norm.is_empty() {
                    continue;
                }
                let source = PathBuf::from(e.get("source").and_then(|v| v.as_str()).unwrap_or(""));
                let key = norm.to_ascii_lowercase();
                let g = groups.entry(key).or_insert_with(|| {
                    let (canonical, _) = canonical_game_path_cached(&mut dir_cache, &game_root, &norm);
                    TargetGroup {
                        virtual_path: canonical,
                        entries: Vec::new(),
                    }
                });
                g.entries.push(GroupEntry {
                    mod_id: mod_id.clone(),
                    kind,
                    source,
                });
            }
        }
    }

    let mut state = load_state(&state_path);
    let mut new_state: HashMap<String, CachedTarget> = HashMap::new();
    let mut resolved_items: Vec<ResolvedItem> = Vec::new();
    let mut keep_resolved: HashSet<String> = HashSet::new();
    let mut jobs: Vec<MaterializeJob> = Vec::new();
    let mut passthrough = 0usize;
    let mut cached = 0usize;

    struct PendingGroup {
        lower_key: String,
        virtual_path: String,
        resolver: &'static str,
        exists_in_game: bool,
        game_file: PathBuf,
        base_file: Option<PathBuf>,
        entries: Vec<GroupEntry>,
        mods: Vec<String>,
    }
    let mut pending: Vec<PendingGroup> = Vec::new();
    let mut to_hash_set: HashSet<PathBuf> = HashSet::new();

    for (lower_key, group) in &groups {
        let game_file = game_root.join(&group.virtual_path);
        let exists_in_game = game_file.is_file();
        let resolver = choose_resolver(&group.virtual_path, &group.entries, exists_in_game);
        let mut mods: Vec<String> = Vec::new();
        for e in &group.entries {
            if !mods.iter().any(|id| id == &e.mod_id) {
                mods.push(e.mod_id.clone());
            }
        }

        if resolver == "replace" || resolver == "add" {
            let source = group.entries.last().map(|e| e.source.clone()).unwrap();
            let size = std::fs::metadata(&source).map(|m| m.len()).unwrap_or(0);
            resolved_items.push(ResolvedItem {
                virtual_path: group.virtual_path.clone(),
                target_path: source,
                resolver,
                exists_in_game,
                size,
                mods,
            });
            passthrough += 1;
            continue;
        }

        let legacy_out_file = legacy_resolved_dir.join(&group.virtual_path);
        if !use_content_addressed {
            keep_resolved.insert(
                legacy_out_file
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase(),
            );
        }

        let (base_file, effective_entries): (Option<PathBuf>, Vec<GroupEntry>) = match resolver {
            "tdelta-upk" | "tdelta-dat" | "tdelta-pck" => {
                if let Some(last_file_idx) = group.entries.iter().rposition(|e| e.kind == EntryKind::File) {
                    (
                        Some(group.entries[last_file_idx].source.clone()),
                        group.entries[last_file_idx + 1..].to_vec(),
                    )
                } else {
                    (
                        exists_in_game.then(|| game_file.clone()),
                        group.entries.clone(),
                    )
                }
            }
            _ => (
                exists_in_game.then(|| game_file.clone()),
                group.entries.clone(),
            ),
        };

        // Fast path: adopt an already-built V2 delta output verified by metadata + hashes.
        if let Some(ad) = adopted.get(lower_key) {
            let adopted_ok = (|| -> Option<(String, String, PathBuf, HashMap<String, FileStamp>, u64)> {
                if ad.resolver != resolver {
                    return None;
                }
                let bf = base_file.as_ref()?;
                let (base_len, base_nanos) = file_meta_stamp(bf).ok()?;
                if base_len != ad.base_len {
                    return None;
                }
                let delta_entries: Vec<&GroupEntry> = effective_entries
                    .iter()
                    .filter(|e| e.kind == EntryKind::Delta)
                    .collect();
                if delta_entries.len() != ad.deltas.len() {
                    return None;
                }
                let mut stamps = HashMap::new();
                stamps.insert(
                    bf.to_string_lossy().to_string(),
                    FileStamp {
                        len: base_len,
                        modified_nanos: base_nanos,
                        hash: ad.base_hash.clone(),
                    },
                );
                let mut hasher = Sha256::new();
                hasher.update(
                    format!(
                        "builder:{BUILDER_VERSION}\nresolver:{resolver}\nbase:{}\n",
                        ad.base_hash
                    )
                    .as_bytes(),
                );
                for (entry, ad_delta) in delta_entries.iter().zip(&ad.deltas) {
                    if !paths_match(&entry.source, &ad_delta.source) {
                        return None;
                    }
                    let (dlen, dnanos) = file_meta_stamp(&entry.source).ok()?;
                    if dlen != ad_delta.len {
                        return None;
                    }
                    stamps.insert(
                        entry.source.to_string_lossy().to_string(),
                        FileStamp {
                            len: dlen,
                            modified_nanos: dnanos,
                            hash: ad_delta.hash.clone(),
                        },
                    );
                    hasher.update(
                        format!(
                            "{}:{}:{}\n",
                            entry.mod_id,
                            entry.kind.as_str(),
                            ad_delta.hash
                        )
                        .as_bytes(),
                    );
                }
                let stack_hash = hex_lower(&hasher.finalize());
                let out_file = output_path_for(
                    &out_root,
                    &group.virtual_path,
                    &stack_hash,
                    use_content_addressed,
                );
                if let Some(ref src) = ad.source_path {
                    if !out_file.is_file() && src.is_file() {
                        move_file_into_place(src, &out_file).ok()?;
                    }
                }
                if !out_file.is_file() {
                    return None;
                }
                let (out_len, out_nanos) = file_meta_stamp(&out_file).ok()?;
                if out_len != ad.out_len {
                    return None;
                }
                stamps.insert(
                    out_file.to_string_lossy().to_string(),
                    FileStamp {
                        len: out_len,
                        modified_nanos: out_nanos,
                        hash: ad.out_hash.clone(),
                    },
                );
                Some((stack_hash, ad.out_hash.clone(), out_file, stamps, out_len))
            })();
            if let Some((stack_hash, out_hash, out_file, stamps, size)) = adopted_ok {
                let output_path = out_file.to_string_lossy().to_string();
                resolved_items.push(ResolvedItem {
                    virtual_path: group.virtual_path.clone(),
                    target_path: out_file,
                    resolver,
                    exists_in_game,
                    size,
                    mods,
                });
                new_state.insert(
                    lower_key.clone(),
                    CachedTarget {
                        builder_version: BUILDER_VERSION,
                        resolver: resolver.to_string(),
                        stack_hash,
                        output_hash: out_hash,
                        output_path,
                        stamps,
                    },
                );
                cached += 1;
                continue;
            }
        }

        let prev_entry = state.get(lower_key);
        let prev = prev_entry.map(|p| &p.stamps);
        if let Some(ref bf) = base_file {
            if bf.is_file() && !has_valid_stamp(bf, prev) {
                to_hash_set.insert(bf.clone());
            }
        }
        for entry in &effective_entries {
            if resolver.starts_with("tdelta-") && entry.kind == EntryKind::File {
                continue;
            }
            if entry.source.is_file() && !has_valid_stamp(&entry.source, prev) {
                to_hash_set.insert(entry.source.clone());
            }
        }
        let prev_out = prev_entry
            .filter(|p| !p.output_path.is_empty())
            .map(|p| PathBuf::from(&p.output_path))
            .unwrap_or_else(|| legacy_out_file.clone());
        if prev.is_some() && prev_out.is_file() && !has_valid_stamp(&prev_out, prev) {
            to_hash_set.insert(prev_out.clone());
        }

        pending.push(PendingGroup {
            lower_key: lower_key.clone(),
            virtual_path: group.virtual_path.clone(),
            resolver,
            exists_in_game,
            game_file,
            base_file,
            entries: effective_entries,
            mods,
        });
    }

    // Hash all unstamped input/base/output files in parallel.
    let mut fresh_stamps: HashMap<PathBuf, Result<FileStamp, String>> = HashMap::new();
    if !to_hash_set.is_empty() {
        emit(json!({
            "event": "progress",
            "fraction": 0.0,
            "stage": "scan",
            "target": "",
        }));
        let files_to_hash: Vec<PathBuf> = to_hash_set.into_iter().collect();
        let next_idx = AtomicUsize::new(0);
        let out_map = Mutex::new(HashMap::with_capacity(files_to_hash.len()));
        let hash_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 8)
            .min(files_to_hash.len());
        std::thread::scope(|s| {
            for _ in 0..hash_threads {
                s.spawn(|| loop {
                    let i = next_idx.fetch_add(1, Ordering::Relaxed);
                    if i >= files_to_hash.len() {
                        break;
                    }
                    let path = &files_to_hash[i];
                    let res = (|| -> Result<FileStamp, String> {
                        let (len, modified_nanos) = file_meta_stamp(path)?;
                        let hash = sha256_file(path)?;
                        Ok(FileStamp {
                            len,
                            modified_nanos,
                            hash,
                        })
                    })();
                    out_map.lock().unwrap().insert(path.clone(), res);
                });
            }
        });
        fresh_stamps = out_map.into_inner().unwrap();
    }

    for pg in pending {
        let prev = state.get(&pg.lower_key);
        let mut stamps = HashMap::new();
        let mut hasher = Sha256::new();
        hasher
            .update(format!("builder:{BUILDER_VERSION}\nresolver:{}\n", pg.resolver).as_bytes());
        let mut stamp_ok = true;
        if let Some(ref bf) = pg.base_file {
            match stamp_file_with_cache(bf, prev.map(|p| &p.stamps), &fresh_stamps, &mut stamps) {
                Ok(h) => hasher.update(format!("base:{h}\n").as_bytes()),
                Err(e) => {
                    stamp_ok = false;
                    emit(json!({"event": "error", "target": pg.virtual_path, "message": e}));
                }
            }
        } else {
            hasher.update(b"base:none\n");
        }
        for entry in &pg.entries {
            if pg.resolver.starts_with("tdelta-") && entry.kind == EntryKind::File {
                continue;
            }
            match stamp_file_with_cache(
                &entry.source,
                prev.map(|p| &p.stamps),
                &fresh_stamps,
                &mut stamps,
            ) {
                Ok(h) => {
                    hasher.update(
                        format!("{}:{}:{h}\n", entry.mod_id, entry.kind.as_str()).as_bytes(),
                    );
                }
                Err(e) => {
                    stamp_ok = false;
                    emit(json!({"event": "error", "target": pg.virtual_path, "message": e}));
                }
            }
        }
        let stack_hash = hex_lower(&hasher.finalize());
        let out_file = output_path_for(
            &out_root,
            &pg.virtual_path,
            &stack_hash,
            use_content_addressed,
        );

        if stamp_ok {
            if let Some(p) = prev {
                if p.builder_version == BUILDER_VERSION
                    && p.resolver == pg.resolver
                    && p.stack_hash == stack_hash
                    && out_file.is_file()
                {
                    if let Ok(out_hash) = stamp_file_with_cache(
                        &out_file,
                        Some(&p.stamps),
                        &fresh_stamps,
                        &mut stamps,
                    ) {
                        if out_hash == p.output_hash {
                            let size = std::fs::metadata(&out_file).map(|m| m.len()).unwrap_or(0);
                            let output_path = out_file.to_string_lossy().to_string();
                            resolved_items.push(ResolvedItem {
                                virtual_path: pg.virtual_path,
                                target_path: out_file,
                                resolver: pg.resolver,
                                exists_in_game: pg.exists_in_game,
                                size,
                                mods: pg.mods,
                            });
                            new_state.insert(
                                pg.lower_key,
                                CachedTarget {
                                    builder_version: BUILDER_VERSION,
                                    resolver: pg.resolver.to_string(),
                                    stack_hash,
                                    output_hash: out_hash,
                                    output_path,
                                    stamps,
                                },
                            );
                            cached += 1;
                            continue;
                        }
                    }
                }
            }
            // Cross-instance cache hit: another instance already built this exact stack hash.
            if use_content_addressed && out_file.is_file() {
                if let Ok(out_hash) = stamp_file(&out_file, None, &mut stamps) {
                    let size = std::fs::metadata(&out_file).map(|m| m.len()).unwrap_or(0);
                    let output_path = out_file.to_string_lossy().to_string();
                    resolved_items.push(ResolvedItem {
                        virtual_path: pg.virtual_path,
                        target_path: out_file,
                        resolver: pg.resolver,
                        exists_in_game: pg.exists_in_game,
                        size,
                        mods: pg.mods,
                    });
                    new_state.insert(
                        pg.lower_key,
                        CachedTarget {
                            builder_version: BUILDER_VERSION,
                            resolver: pg.resolver.to_string(),
                            stack_hash,
                            output_hash: out_hash,
                            output_path,
                            stamps,
                        },
                    );
                    cached += 1;
                    continue;
                }
            }
        }

        jobs.push(MaterializeJob {
            virtual_path: pg.virtual_path,
            lower_key: pg.lower_key,
            resolver: pg.resolver,
            exists_in_game: pg.exists_in_game,
            game_file: pg.game_file,
            base_file: pg.base_file,
            out_file,
            entries: pg.entries,
            mods: pg.mods,
            stack_hash,
            stamps,
        });
    }

    let total_jobs = jobs.len();
    let mut rebuilt = 0usize;
    let mut errors = 0usize;

    if total_jobs > 0 {
        // Determine which UPK jobs add classes, then sort `jobs` in place so
        // class-adding jobs come FIRST and `SharedPrefetch` job indices align
        // 1:1 with `jobs`.
        let mut is_alone: Vec<bool> = jobs
            .iter()
            .map(|j| {
                if j.resolver != "tdelta-upk" {
                    return false;
                }
                j.entries
                    .iter()
                    .filter(|e| e.kind == EntryKind::Delta)
                    .any(|e| {
                        let p = e.source.to_string_lossy();
                        Delta::read_header(p.as_ref())
                            .is_ok_and(|d| !d.added_classes().is_empty())
                    })
            })
            .collect();
        let mut indexed: Vec<(bool, usize, MaterializeJob)> = jobs
            .into_iter()
            .enumerate()
            .map(|(i, j)| (is_alone[i], i, j))
            .collect();
        indexed.sort_by_key(|(al, i, _)| (!*al, *i));
        is_alone = indexed.iter().map(|(al, _, _)| *al).collect();
        jobs = indexed.into_iter().map(|(_, _, j)| j).collect();
        let alone = is_alone;

        let shared_files: Vec<Vec<(String, PathBuf)>> = jobs
            .iter()
            .map(|j| {
                if j.resolver != "tdelta-upk" {
                    return Vec::new();
                }
                j.entries
                    .iter()
                    .filter(|e| e.kind == EntryKind::Delta)
                    .flat_map(|e| {
                        let p = e.source.to_string_lossy().to_string();
                        Delta::read_header(&p)
                            .map(|d| d.shared_files(&p))
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .collect();
        let has_shared = shared_files.iter().any(|v| !v.is_empty());

        const DB_WEIGHT: f64 = 64.0 * 1024.0 * 1024.0;
        let stage_at = |stage: &str| match stage {
            "apply" => 0.3,
            "save" => 0.5,
            _ => 0.0,
        };
        let sizes: Vec<f64> = jobs
            .iter()
            .map(|j| {
                j.base_file
                    .as_ref()
                    .and_then(|bf| std::fs::metadata(bf).ok())
                    .map(|m| m.len() as f64)
                    .unwrap_or(0.0)
                    .max(1024.0 * 1024.0)
            })
            .collect();
        let db_dirs: HashSet<PathBuf> = jobs
            .iter()
            .filter(|j| j.resolver == "tdelta-upk")
            .map(|j| {
                j.game_file
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf()
            })
            .collect();
        let total_weight = (sizes.iter().sum::<f64>() + DB_WEIGHT * db_dirs.len() as f64).max(1.0);

        let prefetch = std::sync::Arc::new(SharedPrefetch::new(
            &shared_files,
            parallel,
            shared_budget,
        ));
        let dbs: Mutex<HashMap<PathBuf, &'static ClassDb>> = Mutex::new(HashMap::new());
        let mut initial_overrides: HashMap<PathBuf, HashMap<String, PathBuf>> = HashMap::new();
        for item in &resolved_items {
            if item.resolver == "tdelta-upk" || extension_lower(&item.virtual_path) == "u" {
                let gf = game_root.join(&item.virtual_path);
                let dir = gf.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
                let fname = gf
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if !fname.is_empty() && item.target_path.is_file() {
                    initial_overrides
                        .entry(dir)
                        .or_default()
                        .insert(fname, item.target_path.clone());
                }
            }
        }
        let script_overrides: Mutex<HashMap<PathBuf, HashMap<String, PathBuf>>> =
            Mutex::new(initial_overrides);
        let emit_lock = Mutex::new(&mut *emit);
        let state_lock = Mutex::new(&mut new_state);
        let items_lock = Mutex::new(&mut resolved_items);
        let counters = Mutex::new((0usize, 0usize));

        struct Sched {
            next: usize,
            running: HashSet<usize>,
            alone_running: bool,
            finished: Vec<bool>,
            done_weight: f64,
            stages: BTreeMap<usize, f64>,
        }
        let sched = Mutex::new(Sched {
            next: 0,
            running: HashSet::new(),
            alone_running: false,
            finished: vec![false; total_jobs],
            done_weight: 0.0,
            stages: BTreeMap::new(),
        });
        let changed = Condvar::new();
        let report_progress = |job_idx: usize, share: f64, stage: &str, target: &str| {
            let fraction = {
                let mut sc = sched.lock().unwrap();
                sc.stages.insert(job_idx, share);
                ((sc.done_weight + sc.stages.values().sum::<f64>()) / total_weight).min(1.0)
            };
            (*emit_lock.lock().unwrap())(json!({
                "event": "progress",
                "fraction": fraction,
                "stage": stage,
                "target": target,
            }));
        };

        let run_job = |job_idx: usize| -> Result<Applied, String> {
            let job = &jobs[job_idx];
            let job_size = sizes[job_idx];
            match job.resolver {
                "ini" | "loc" => {
                    let base_bytes = match &job.base_file {
                        Some(bf) => Some(
                            std::fs::read(bf)
                                .map_err(|e| format!("read base {}: {e}", bf.display()))?,
                        ),
                        None => None,
                    };
                    let mut patch_bufs = Vec::with_capacity(job.entries.len());
                    for e in &job.entries {
                        let b = std::fs::read(&e.source)
                            .map_err(|err| format!("read {}: {err}", e.source.display()))?;
                        patch_bufs.push(b);
                    }
                    let patch_refs: Vec<&[u8]> = patch_bufs.iter().map(|v| v.as_slice()).collect();
                    let merged = merge_ini_bytes(base_bytes.as_deref(), &patch_refs);
                    write_atomic(&job.out_file, &merged)?;
                    Ok(Applied::default())
                }
                "json" => {
                    let base_bytes = match &job.base_file {
                        Some(bf) => Some(
                            std::fs::read(bf)
                                .map_err(|e| format!("read base {}: {e}", bf.display()))?,
                        ),
                        None => None,
                    };
                    let mut patch_bufs = Vec::with_capacity(job.entries.len());
                    for e in &job.entries {
                        let b = std::fs::read(&e.source)
                            .map_err(|err| format!("read {}: {err}", e.source.display()))?;
                        patch_bufs.push(b);
                    }
                    let patch_refs: Vec<&[u8]> = patch_bufs.iter().map(|v| v.as_slice()).collect();
                    let merged = merge_json_bytes(base_bytes.as_deref(), &patch_refs)?;
                    write_atomic(&job.out_file, &merged)?;
                    Ok(Applied::default())
                }
                "tdelta-dat" => {
                    report_progress(job_idx, 0.0, "open", &job.virtual_path);
                    let base = job
                        .base_file
                        .as_ref()
                        .ok_or_else(|| format!("missing base file for {}", job.virtual_path))?;
                    let dir = job
                        .game_file
                        .parent()
                        .unwrap_or_else(|| Path::new("."));
                    let tokens = Tokens::for_dir(dir);
                    let base_bytes = std::fs::read(base)
                        .map_err(|e| format!("read {}: {e}", base.display()))?;
                    let mut m = parse_obscured(&base_bytes, &tokens)
                        .map_err(|e| format!("parse {}: {e}", base.display()))?;
                    report_progress(
                        job_idx,
                        stage_at("apply") * job_size,
                        "apply",
                        &job.virtual_path,
                    );
                    let mut total = Applied::default();
                    for e in job.entries.iter().filter(|e| e.kind == EntryKind::Delta) {
                        let pf = prefetch.clone();
                        let d = Delta::read_lazy(&e.source, move |f, h| pf.take(f, h))
                            .map_err(|err| format!("read delta {}: {err}", e.source.display()))?;
                        let r = mdelta::apply(&tokens, &mut m, &d)
                            .map_err(|err| format!("apply delta {}: {err}", e.source.display()))?;
                        total.added += r.added;
                        total.replaced += r.replaced;
                        total.deleted += r.deleted;
                        total.drift.extend(r.drift);
                        total.warnings.extend(r.warnings);
                    }
                    report_progress(
                        job_idx,
                        stage_at("save") * job_size,
                        "save",
                        &job.virtual_path,
                    );
                    write_atomic(&job.out_file, &write_obscured(&m, &tokens))?;
                    Ok(total)
                }
                "tdelta-pck" => {
                    report_progress(job_idx, 0.0, "open", &job.virtual_path);
                    let base = job
                        .base_file
                        .as_ref()
                        .ok_or_else(|| format!("missing base file for {}", job.virtual_path))?;
                    let base_bytes = std::fs::read(base)
                        .map_err(|e| format!("read {}: {e}", base.display()))?;
                    let mut p = WwisePackage::parse(&base_bytes)
                        .map_err(|e| format!("parse {}: {e}", base.display()))?;
                    report_progress(
                        job_idx,
                        stage_at("apply") * job_size,
                        "apply",
                        &job.virtual_path,
                    );
                    let mut total = Applied::default();
                    for e in job.entries.iter().filter(|e| e.kind == EntryKind::Delta) {
                        let pf = prefetch.clone();
                        let d = Delta::read_lazy(&e.source, move |f, h| pf.take(f, h))
                            .map_err(|err| format!("read delta {}: {err}", e.source.display()))?;
                        let r = wdelta::apply(&mut p, &d)
                            .map_err(|err| format!("apply delta {}: {err}", e.source.display()))?;
                        total.added += r.added;
                        total.replaced += r.replaced;
                        total.deleted += r.deleted;
                        total.drift.extend(r.drift);
                        total.warnings.extend(r.warnings);
                    }
                    report_progress(
                        job_idx,
                        stage_at("save") * job_size,
                        "save",
                        &job.virtual_path,
                    );
                    write_atomic(&job.out_file, &p.to_bytes())?;
                    Ok(total)
                }
                "tdelta-upk" => {
                    let base = job
                        .base_file
                        .as_ref()
                        .ok_or_else(|| format!("missing base file for {}", job.virtual_path))?;
                    let dir = job
                        .game_file
                        .parent()
                        .unwrap_or_else(|| Path::new("."))
                        .to_path_buf();
                    let deltas: Vec<Delta> = job
                        .entries
                        .iter()
                        .filter(|e| e.kind == EntryKind::Delta)
                        .map(|e| {
                            let pf = prefetch.clone();
                            Delta::read_lazy(&e.source, move |f, h| pf.take(f, h))
                        })
                        .collect::<Result<_, _>>()
                        .map_err(|e| format!("read delta: {e}"))?;
                    let db = {
                        let mut dbs = dbs.lock().unwrap();
                        match dbs.get(&dir) {
                            Some(&db) => db,
                            None => {
                                let overrides = script_overrides
                                    .lock()
                                    .unwrap()
                                    .get(&dir)
                                    .cloned()
                                    .unwrap_or_default();
                                report_progress(job_idx, 0.0, "classes", &job.virtual_path);
                                let db = load_class_db_with_overrides(&dir, &overrides)
                                    .map_err(|e| format!("load class db: {e}"))?;
                                sched.lock().unwrap().done_weight += DB_WEIGHT;
                                dbs.insert(dir.clone(), db);
                                db
                            }
                        }
                    };
                    if let Some(parent) = job.out_file.parent() {
                        std::fs::create_dir_all(parent)
                            .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                    }
                    let tmp = unique_tmp_path(&job.out_file);
                    let applied = apply_upk_deltas(
                        db,
                        &dir,
                        &base.to_string_lossy(),
                        Some(&job.game_file),
                        &deltas,
                        &tmp.to_string_lossy(),
                        &mut |stage| {
                            report_progress(job_idx, stage_at(stage) * job_size, stage, &job.virtual_path);
                        },
                    )
                    .map_err(|e| {
                        let _ = std::fs::remove_file(&tmp);
                        format!("apply upk deltas: {e}")
                    })?;
                    std::fs::rename(&tmp, &job.out_file).map_err(|e| {
                        let _ = std::fs::remove_file(&tmp);
                        format!("rename {} -> {}: {e}", tmp.display(), job.out_file.display())
                    })?;
                    if deltas
                        .iter()
                        .any(|d| d.added_classes().iter().any(|c| db.class(c).is_none()))
                    {
                        let fname = job
                            .game_file
                            .file_name()
                            .map(|n| n.to_string_lossy().to_ascii_lowercase())
                            .unwrap_or_default();
                        let mut ov = script_overrides.lock().unwrap();
                        let map = ov.entry(dir.clone()).or_default();
                        map.insert(fname, job.out_file.clone());
                        let reloaded = load_class_db_with_overrides(&dir, map)
                            .map_err(|e| format!("reload class db: {e}"))?;
                        dbs.lock().unwrap().insert(dir, reloaded);
                    }
                    Ok(applied)
                }
                other => Err(format!("unknown resolver '{other}'")),
            }
        };

        let workers = parallel.min(total_jobs).max(1);
        let prefetch_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .max(1);
        std::thread::scope(|s| {
            if has_shared {
                for _ in 0..prefetch_threads {
                    s.spawn(|| prefetch.work());
                }
            }
            let runners: Vec<_> = (0..workers)
                .map(|_| {
                    s.spawn(|| loop {
                        let job_idx = {
                            let mut sc = sched.lock().unwrap();
                            loop {
                                if sc.next >= total_jobs {
                                    return;
                                }
                                let idx = sc.next;
                                if !sc.alone_running && (!alone[idx] || sc.running.is_empty()) {
                                    sc.next += 1;
                                    sc.running.insert(idx);
                                    sc.alone_running = alone[idx];
                                    break idx;
                                }
                                sc = changed.wait(sc).unwrap();
                            }
                        };
                        let job = &jobs[job_idx];
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            run_job(job_idx)
                        }))
                        .unwrap_or_else(|p| {
                            let what = p
                                .downcast_ref::<String>()
                                .cloned()
                                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                                .unwrap_or_default();
                            Err(format!("internal error: {what}"))
                        });
                        match result {
                            Ok(applied) => {
                                {
                                    let mut em = emit_lock.lock().unwrap();
                                    for w in &applied.warnings {
                                        em(json!({"event": "warning", "target": job.virtual_path, "text": w}));
                                    }
                                    for d in &applied.drift {
                                        em(json!({"event": "drift", "target": job.virtual_path, "text": d}));
                                    }
                                    for m in &applied.merged {
                                        em(json!({"event": "merged", "target": job.virtual_path, "text": m}));
                                    }
                                }
                                let mut stamps = job.stamps.clone();
                                let out_hash = stamp_file(&job.out_file, None, &mut stamps)
                                    .unwrap_or_default();
                                let size = std::fs::metadata(&job.out_file)
                                    .map(|m| m.len())
                                    .unwrap_or(0);
                                let output_path = job.out_file.to_string_lossy().to_string();
                                state_lock.lock().unwrap().insert(
                                    job.lower_key.clone(),
                                    CachedTarget {
                                        builder_version: BUILDER_VERSION,
                                        resolver: job.resolver.to_string(),
                                        stack_hash: job.stack_hash.clone(),
                                        output_hash: out_hash,
                                        output_path,
                                        stamps,
                                    },
                                );
                                items_lock.lock().unwrap().push(ResolvedItem {
                                    virtual_path: job.virtual_path.clone(),
                                    target_path: job.out_file.clone(),
                                    resolver: job.resolver,
                                    exists_in_game: job.exists_in_game,
                                    size,
                                    mods: job.mods.clone(),
                                });
                                counters.lock().unwrap().0 += 1;
                            }
                            Err(msg) => {
                                (*emit_lock.lock().unwrap())(json!({
                                    "event": "error",
                                    "target": job.virtual_path,
                                    "message": msg,
                                }));
                                counters.lock().unwrap().1 += 1;
                            }
                        }
                        let (fraction, finished_before) = {
                            let mut sc = sched.lock().unwrap();
                            sc.running.remove(&job_idx);
                            if alone[job_idx] {
                                sc.alone_running = false;
                            }
                            sc.finished[job_idx] = true;
                            sc.stages.remove(&job_idx);
                            sc.done_weight += sizes[job_idx];
                            let frac =
                                ((sc.done_weight + sc.stages.values().sum::<f64>()) / total_weight)
                                    .min(1.0);
                            let fb = sc
                                .finished
                                .iter()
                                .position(|f| !f)
                                .unwrap_or(total_jobs);
                            changed.notify_all();
                            (frac, fb)
                        };
                        if has_shared {
                            prefetch.finished_before(finished_before);
                        }
                        (*emit_lock.lock().unwrap())(json!({
                            "event": "progress",
                            "fraction": fraction,
                            "stage": "done",
                            "target": job.virtual_path,
                        }));
                    })
                })
                .collect();
            for r in runners {
                let _ = r.join();
            }
            prefetch.stop();
        });
        let (r, e) = *counters.lock().unwrap();
        rebuilt = r;
        errors = e;
    }

    // Remove stale resolved files (legacy layout) or count dropped targets (shared cache).
    let removed = if use_content_addressed {
        if legacy_resolved_dir.is_dir() {
            let _ = std::fs::remove_dir_all(&legacy_resolved_dir);
        }
        state.keys().filter(|k| !new_state.contains_key(*k)).count()
    } else {
        prune_resolved_dir(&legacy_resolved_dir, &keep_resolved)
    };

    // Keep state sorted deterministically.
    resolved_items.sort_by(|a, b| {
        a.virtual_path
            .to_ascii_lowercase()
            .cmp(&b.virtual_path.to_ascii_lowercase())
    });

    let files_json: Vec<Value> = resolved_items
        .iter()
        .map(|it| {
            json!({
                "virtual": it.virtual_path,
                "target": it.target_path.to_string_lossy(),
                "resolver": it.resolver,
                "existsInGame": it.exists_in_game,
                "size": it.size,
                "mods": it.mods,
            })
        })
        .collect();
    let manifest_doc = json!({
        "version": 1,
        "gameRoot": game_root.to_string_lossy(),
        "files": files_json,
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest_doc)?;
    write_atomic(&manifest_path, &manifest_bytes)?;
    state.retain(|k, _| new_state.contains_key(k));
    save_state(&state_path, &new_state)?;

    let summary = ResolveSummary {
        manifest_path: manifest_path.clone(),
        total: resolved_items.len(),
        rebuilt,
        cached,
        passthrough,
        removed,
        errors,
    };
    emit(json!({
        "event": "done",
        "manifest": manifest_path.to_string_lossy(),
        "total": summary.total,
        "rebuilt": summary.rebuilt,
        "cached": summary.cached,
        "passthrough": summary.passthrough,
        "removed": summary.removed,
        "errors": summary.errors,
    }));
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tempest-v3-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ini_merge_handles_all_prefixes_and_crlf() {
        let base = "[Engine.Engine]\r\nMaxFPS=60\r\n+NativePackages=Core\r\n+NativePackages=RemoveMe\r\nOldKey=1\r\n";
        let patch1 = "[Engine.Engine]\nMaxFPS=144\n+NativePackages=ModA\n+NativePackages=Core\n-NativePackages=RemoveMe\n!OldKey\n";
        let patch2 = "[Engine.Engine]\n+NativePackages=ModB\n[Custom.Section]\nEnabled=True\n";
        let out = merge_ini_bytes(Some(base.as_bytes()), &[patch1.as_bytes(), patch2.as_bytes()]);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\r\n"), "CRLF preserved");
        assert!(text.contains("MaxFPS=144"));
        assert!(!text.contains("MaxFPS=60"));
        assert_eq!(text.matches("NativePackages=Core").count(), 1);
        assert!(!text.contains("RemoveMe"));
        assert!(!text.contains("OldKey"));
        assert!(text.contains("+NativePackages=ModA"));
        assert!(text.contains("+NativePackages=ModB"));
        assert!(text.contains("[Custom.Section]\r\nEnabled=True"));
    }

    #[test]
    fn loc_merge_round_trips_utf16le_bom() {
        let base_text = "[Champion]\r\nName=BaseName\r\nDesc=Original\r\n";
        let base_bytes = encode_text(base_text, TextEncoding::Utf16LeBom);
        let patch_utf8 = b"[Champion]\nName=ModdedName\nTag=New\n";
        let out = merge_ini_bytes(Some(&base_bytes), &[patch_utf8]);
        assert!(out.starts_with(&[0xFF, 0xFE]), "UTF-16LE BOM preserved");
        let decoded = decode_text(&out);
        assert_eq!(decoded.encoding, TextEncoding::Utf16LeBom);
        assert!(decoded.text.contains("Name=ModdedName"));
        assert!(decoded.text.contains("Desc=Original"));
        assert!(decoded.text.contains("Tag=New"));
    }

    #[test]
    fn json_merge_patch_rfc7396() {
        let base = br#"{"a":1,"nested":{"keep":true,"drop":"bye"},"arr":[1,2]}"#;
        let patch = br#"{"b":2,"nested":{"drop":null,"add":"hi"},"arr":[3]}"#;
        let out = merge_json_bytes(Some(base), &[patch]).unwrap();
        let val: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(val["a"], 1);
        assert_eq!(val["b"], 2);
        assert_eq!(val["nested"]["keep"], true);
        assert!(val["nested"].get("drop").is_none());
        assert_eq!(val["nested"]["add"], "hi");
        assert_eq!(val["arr"], json!([3]));
    }

    #[test]
    fn resolve_passthrough_cache_and_prune() {
        let root = temp_dir("cache");
        let game = root.join("game");
        let store = root.join("store");
        let v3 = game.join(".tempest/v3");
        std::fs::create_dir_all(game.join("ChaosGame/Config")).unwrap();
        std::fs::create_dir_all(game.join("ChaosGame/CookedPCConsole")).unwrap();
        std::fs::create_dir_all(&store).unwrap();

        let pristine_ini = "[Engine]\nValue=1\n";
        let pristine_upk = b"PRISTINE-UPK";
        std::fs::write(game.join("ChaosGame/Config/DefaultEngine.ini"), pristine_ini).unwrap();
        std::fs::write(game.join("ChaosGame/CookedPCConsole/Test.upk"), pristine_upk).unwrap();

        let mod_ini = store.join("mod.ini");
        let mod_upk = store.join("Test.upk");
        let mod_new = store.join("BrandNew.bin");
        std::fs::write(&mod_ini, "[Engine]\nValue=2\n").unwrap();
        std::fs::write(&mod_upk, b"MODDED-UPK").unwrap();
        std::fs::write(&mod_new, b"NEW-FILE").unwrap();

        let plan_path = v3.join("plan.json");
        std::fs::create_dir_all(&v3).unwrap();
        let plan = json!({
            "version": 1,
            "gameRoot": game.to_string_lossy(),
            "v3Dir": v3.to_string_lossy(),
            "mods": [{
                "id": "m1",
                "name": "Mod 1",
                "version": "1.0.0",
                "storeDir": store.to_string_lossy(),
                "entries": [
                    { "kind": "ini", "target": "ChaosGame/Config/DefaultEngine.ini", "source": mod_ini.to_string_lossy() },
                    { "kind": "file", "target": "ChaosGame/CookedPCConsole/Test.upk", "source": mod_upk.to_string_lossy() },
                    { "kind": "file", "target": "ChaosGame/CookedPCConsole/BrandNew.bin", "source": mod_new.to_string_lossy() }
                ]
            }]
        });
        std::fs::write(&plan_path, serde_json::to_vec_pretty(&plan).unwrap()).unwrap();

        // Run 1: builds INI, passthrough for UPK & BrandNew.
        let r1 = resolve(&plan_path, &mut |_| {}).unwrap();
        assert_eq!(r1.errors, 0);
        assert_eq!(r1.total, 3);
        assert_eq!(r1.rebuilt, 1);
        assert_eq!(r1.passthrough, 2);
        assert_eq!(r1.cached, 0);
        // Pristine game files MUST be untouched!
        assert_eq!(
            std::fs::read_to_string(game.join("ChaosGame/Config/DefaultEngine.ini")).unwrap(),
            pristine_ini
        );
        assert_eq!(
            std::fs::read(game.join("ChaosGame/CookedPCConsole/Test.upk")).unwrap(),
            pristine_upk
        );

        let manifest: Value =
            serde_json::from_slice(&std::fs::read(&r1.manifest_path).unwrap()).unwrap();
        let files = manifest["files"].as_array().unwrap();
        let test_entry = files
            .iter()
            .find(|f| f["virtual"] == "ChaosGame/CookedPCConsole/Test.upk")
            .unwrap();
        assert_eq!(test_entry["resolver"], "replace");
        assert_eq!(test_entry["target"].as_str().unwrap(), mod_upk.to_string_lossy());
        assert_eq!(test_entry["existsInGame"], true);
        let new_entry = files
            .iter()
            .find(|f| f["virtual"] == "ChaosGame/CookedPCConsole/BrandNew.bin")
            .unwrap();
        assert_eq!(new_entry["resolver"], "add");
        assert_eq!(new_entry["existsInGame"], false);

        // Run 2: cached.
        let r2 = resolve(&plan_path, &mut |_| {}).unwrap();
        assert_eq!(r2.rebuilt, 0);
        assert_eq!(r2.cached, 1);
        assert_eq!(r2.passthrough, 2);

        // Run 3: empty mods -> stale resolved INI pruned.
        let empty_plan = json!({
            "version": 1,
            "gameRoot": game.to_string_lossy(),
            "v3Dir": v3.to_string_lossy(),
            "mods": []
        });
        std::fs::write(&plan_path, serde_json::to_vec_pretty(&empty_plan).unwrap()).unwrap();
        let r3 = resolve(&plan_path, &mut |_| {}).unwrap();
        assert_eq!(r3.total, 0);
        assert_eq!(r3.removed, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_wwise_pck_delta_without_modifying_pristine() {
        use crate::wwise::akpk::{Entry, Package as Akpk};
        use crate::wwise::delta as wdelta;

        let root = temp_dir("pck");
        let game = root.join("game");
        let store = root.join("store");
        let v3 = game.join(".tempest/v3");
        std::fs::create_dir_all(game.join("ChaosGame/CookedPCConsole")).unwrap();
        std::fs::create_dir_all(&store).unwrap();
        std::fs::create_dir_all(&v3).unwrap();

        let make_pck = |payload: &[u8]| {
            let mut p = Akpk::default();
            p.version = 1;
            p.languages = vec![(0, "SFX".to_string())];
            p.streams = vec![Entry {
                id: 42,
                block: 1,
                language: 0,
                data: payload.to_vec(),
            }];
            p.to_bytes()
        };

        let base_bytes = make_pck(b"ORIGINAL-WEM-DATA-0123456789");
        let edited_bytes = make_pck(b"MODIFIED-WEM-DATA-9876543210");
        let base_path = game.join("ChaosGame/CookedPCConsole/Test.pck");
        std::fs::write(&base_path, &base_bytes).unwrap();

        let base_pck = Akpk::parse(&base_bytes).unwrap();
        let edited_pck = Akpk::parse(&edited_bytes).unwrap();
        let delta = wdelta::create(
            wdelta::Base::Package(&base_pck),
            &edited_pck,
            "ChaosGame/CookedPCConsole/Test.pck",
        )
        .unwrap();
        let delta_path = store.join("Test.pck.tdelta");
        delta.write(&delta_path).unwrap();

        let plan_path = v3.join("plan.json");
        let plan = json!({
            "version": 1,
            "gameRoot": game.to_string_lossy(),
            "v3Dir": v3.to_string_lossy(),
            "mods": [{
                "id": "sound-mod",
                "name": "Sound Mod",
                "version": "1.0.0",
                "storeDir": store.to_string_lossy(),
                "entries": [{
                    "kind": "delta",
                    "target": "ChaosGame/CookedPCConsole/Test.pck",
                    "source": delta_path.to_string_lossy()
                }]
            }]
        });
        std::fs::write(&plan_path, serde_json::to_vec_pretty(&plan).unwrap()).unwrap();

        let summary = resolve(&plan_path, &mut |_| {}).unwrap();
        assert_eq!(summary.errors, 0);
        assert_eq!(summary.rebuilt, 1);

        // Pristine untouched.
        assert_eq!(std::fs::read(&base_path).unwrap(), base_bytes);
        // Resolved matches edited payload.
        let resolved_pck =
            std::fs::read(v3.join("resolved/ChaosGame/CookedPCConsole/Test.pck")).unwrap();
        let parsed = Akpk::parse(&resolved_pck).unwrap();
        assert_eq!(parsed.streams[0].data, b"MODIFIED-WEM-DATA-9876543210");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_adopts_prebuilt_delta_output_and_falls_back_on_mismatch() {
        use crate::wwise::akpk::{Entry, Package as Akpk};
        use crate::wwise::delta as wdelta;

        let root = temp_dir("adopt");
        let game = root.join("game");
        let store = root.join("store");
        let v3 = game.join(".tempest/v3");
        let resolved_dir = v3.join("resolved/ChaosGame/CookedPCConsole");
        std::fs::create_dir_all(game.join("ChaosGame/CookedPCConsole")).unwrap();
        std::fs::create_dir_all(&store).unwrap();
        std::fs::create_dir_all(&resolved_dir).unwrap();

        let make_pck = |payload: &[u8]| {
            let mut p = Akpk::default();
            p.version = 1;
            p.languages = vec![(0, "SFX".to_string())];
            p.streams = vec![Entry {
                id: 7,
                block: 1,
                language: 0,
                data: payload.to_vec(),
            }];
            p.to_bytes()
        };

        let base_bytes = make_pck(b"BASE-WEM-DATA-1111111111");
        let edited_bytes = make_pck(b"ADOPTED-WEM-DATA-2222222222");
        let base_path = game.join("ChaosGame/CookedPCConsole/Adopt.pck");
        std::fs::write(&base_path, &base_bytes).unwrap();
        let out_path = resolved_dir.join("Adopt.pck");
        std::fs::write(&out_path, &edited_bytes).unwrap();

        let base_pck = Akpk::parse(&base_bytes).unwrap();
        let edited_pck = Akpk::parse(&edited_bytes).unwrap();
        let delta = wdelta::create(
            wdelta::Base::Package(&base_pck),
            &edited_pck,
            "ChaosGame/CookedPCConsole/Adopt.pck",
        )
        .unwrap();
        let delta_path = store.join("Adopt.pck.tdelta");
        delta.write(&delta_path).unwrap();

        let plan_path = v3.join("plan.json");
        let plan = json!({
            "version": 1,
            "gameRoot": game.to_string_lossy(),
            "v3Dir": v3.to_string_lossy(),
            "adopted": {
                "chaosgame/cookedpcconsole/adopt.pck": {
                    "resolver": "tdelta-pck",
                    "baseLen": base_bytes.len() as u64,
                    "baseHash": sha256_file(&base_path).unwrap(),
                    "outLen": edited_bytes.len() as u64,
                    "outHash": sha256_file(&out_path).unwrap(),
                    "deltas": [{
                        "source": delta_path.to_string_lossy(),
                        "len": std::fs::metadata(&delta_path).unwrap().len(),
                        "hash": sha256_file(&delta_path).unwrap(),
                    }]
                }
            },
            "mods": [{
                "id": "sound-mod",
                "name": "Sound Mod",
                "version": "1.0.0",
                "storeDir": store.to_string_lossy(),
                "entries": [{
                    "kind": "delta",
                    "target": "ChaosGame/CookedPCConsole/Adopt.pck",
                    "source": delta_path.to_string_lossy()
                }]
            }]
        });
        std::fs::write(&plan_path, serde_json::to_vec_pretty(&plan).unwrap()).unwrap();

        // Run 1: adopts directly with 0 rebuilds.
        let r1 = resolve(&plan_path, &mut |_| {}).unwrap();
        assert_eq!(r1.errors, 0);
        assert_eq!(r1.rebuilt, 0);
        assert_eq!(r1.cached, 1);

        // Run 2 (without adopted map): hits state.json written by Run 1.
        let mut plan_no_adopt = plan.clone();
        plan_no_adopt.as_object_mut().unwrap().remove("adopted");
        std::fs::write(&plan_path, serde_json::to_vec_pretty(&plan_no_adopt).unwrap()).unwrap();
        let r2 = resolve(&plan_path, &mut |_| {}).unwrap();
        assert_eq!(r2.errors, 0);
        assert_eq!(r2.rebuilt, 0);
        assert_eq!(r2.cached, 1);

        // Run 3: mismatched outLen in adopted map (and fresh state) falls back to rebuild.
        let _ = std::fs::remove_file(v3.join("state.json"));
        let mut bad_plan = plan.clone();
        bad_plan["adopted"]["chaosgame/cookedpcconsole/adopt.pck"]["outLen"] = json!(999999);
        std::fs::write(&plan_path, serde_json::to_vec_pretty(&bad_plan).unwrap()).unwrap();
        let r3 = resolve(&plan_path, &mut |_| {}).unwrap();
        assert_eq!(r3.errors, 0);
        assert_eq!(r3.rebuilt, 1);
        assert_eq!(r3.cached, 0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn choose_resolver_respects_whole_file_over_delta_priority() {
        let delta_entry = GroupEntry {
            mod_id: "delta-mod".into(),
            kind: EntryKind::Delta,
            source: PathBuf::from("a.tdelta"),
        };
        let file_entry = GroupEntry {
            mod_id: "file-mod".into(),
            kind: EntryKind::File,
            source: PathBuf::from("a.upk"),
        };
        // Whole file applied AFTER delta -> whole file wins (replace/add).
        assert_eq!(
            choose_resolver(
                "ChaosGame/CookedPCConsole/Test.upk",
                &[delta_entry.clone(), file_entry.clone()],
                true
            ),
            "replace"
        );
        assert_eq!(
            choose_resolver(
                "ChaosGame/CookedPCConsole/Test.upk",
                &[delta_entry.clone(), file_entry.clone()],
                false
            ),
            "add"
        );
        // Delta applied AFTER whole file -> delta builds on top of whole file.
        assert_eq!(
            choose_resolver(
                "ChaosGame/CookedPCConsole/Test.upk",
                &[file_entry, delta_entry],
                true
            ),
            "tdelta-upk"
        );
    }

    #[test]
    fn resolve_content_addressed_cache_shares_across_instances_and_cleans_legacy_resolved() {
        let root = temp_dir("shared-cache");
        let cache = root.join("cache");
        let store = root.join("store");
        let game1 = root.join("game1");
        let game2 = root.join("game2");
        let v3_1 = game1.join(".tempest/v3");
        let v3_2 = game2.join(".tempest/v3");
        std::fs::create_dir_all(game1.join("ChaosGame/Config")).unwrap();
        std::fs::create_dir_all(game2.join("ChaosGame/Config")).unwrap();
        std::fs::create_dir_all(v3_1.join("resolved/stale")).unwrap();
        std::fs::write(v3_1.join("resolved/stale/old.ini"), b"old").unwrap();
        std::fs::create_dir_all(&v3_2).unwrap();
        std::fs::create_dir_all(&store).unwrap();

        let base_ini = b"[Engine]\nBase=1\n";
        let mod_ini = store.join("mod.ini");
        std::fs::write(game1.join("ChaosGame/Config/DefaultEngine.ini"), base_ini).unwrap();
        std::fs::write(game2.join("ChaosGame/Config/DefaultEngine.ini"), base_ini).unwrap();
        std::fs::write(&mod_ini, b"[Engine]\nModded=2\n").unwrap();

        let make_plan = |game: &Path, v3: &Path| {
            json!({
                "version": 1,
                "gameRoot": game.to_string_lossy(),
                "v3Dir": v3.to_string_lossy(),
                "cacheDir": cache.to_string_lossy(),
                "mods": [{
                    "id": "m1",
                    "name": "Mod 1",
                    "version": "1.0.0",
                    "storeDir": store.to_string_lossy(),
                    "entries": [
                        { "kind": "ini", "target": "ChaosGame/Config/DefaultEngine.ini", "source": mod_ini.to_string_lossy() }
                    ]
                }]
            })
        };

        let plan1 = v3_1.join("plan.json");
        std::fs::write(&plan1, serde_json::to_vec_pretty(&make_plan(&game1, &v3_1)).unwrap()).unwrap();
        let r1 = resolve(&plan1, &mut |_| {}).unwrap();
        assert_eq!(r1.errors, 0);
        assert_eq!(r1.rebuilt, 1);
        assert!(!v3_1.join("resolved").exists(), "legacy resolved dir must be cleaned up");

        let m1: Value = serde_json::from_slice(&std::fs::read(&r1.manifest_path).unwrap()).unwrap();
        let target1 = m1["files"][0]["target"].as_str().unwrap().to_string();
        assert!(Path::new(&target1).starts_with(&cache), "output must live in shared cache: {target1}");

        // Second instance with identical base + mod hits the shared cache without rebuilding.
        let plan2 = v3_2.join("plan.json");
        std::fs::write(&plan2, serde_json::to_vec_pretty(&make_plan(&game2, &v3_2)).unwrap()).unwrap();
        let r2 = resolve(&plan2, &mut |_| {}).unwrap();
        assert_eq!(r2.errors, 0);
        assert_eq!(r2.rebuilt, 0);
        assert_eq!(r2.cached, 1);
        assert!(!v3_2.join("resolved").exists(), "v3 dir must not contain resolved/");

        let m2: Value = serde_json::from_slice(&std::fs::read(&r2.manifest_path).unwrap()).unwrap();
        let target2 = m2["files"][0]["target"].as_str().unwrap().to_string();
        assert_eq!(target1, target2, "both instances must share exact cached file path");

        let _ = std::fs::remove_dir_all(&root);
    }
}
