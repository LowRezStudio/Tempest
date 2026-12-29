//! The folder of a mod project, made to live in git: one file per edited
//! object, table row or sound, so that people working on the same mod change
//! different files, and readable text wherever the content is text.
//!
//! ```text
//! project.json                         name, version, mod page, id ranges
//! edits/objects/<package>/<object>.tdelta   one object's change (`split`)
//! edits/tables/<file>/<table>/<key>.json    one row's change
//! edits/sounds/<pck>/<media id>.wem         a replaced sound
//! edits/whole/{game,project}/<path>         packages that cannot be split
//! edits/whole/outside/<hash>-<name>         packages from elsewhere
//! .studio/                                  this computer's state (ignored)
//! ```
//!
//! This module knows the files; `serve::project_calls` moves edits between
//! them and the open packages. Every file is compared three ways: what it
//! was when the Studio last read or wrote it (*seen*), what it is on disk,
//! and what the open edits would write. Whoever changed it alone wins; both
//! is merged where the content allows, else asked.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value as J};
use sha2::{Digest as _, Sha256};
use tempest_upk::io::{Error, Result};

use crate::delta::Delta;

/// The newest `project.json` this build reads.
pub const FORMAT: u64 = 1;
pub const FILE: &str = "project.json";
pub const EDITS: &str = "edits";
/// Folder of what belongs to this computer.
pub const LOCAL: &str = ".studio";

pub type Hash = [u8; 32];

pub fn hash(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

pub fn hex(h: &[u8]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

// ----------------------------------------------------------------------------
// Names
// ----------------------------------------------------------------------------

const COOKED: &str = "ChaosGame/CookedPCConsole/";
/// Longest file name (without its extension) made from an object's path.
const LONGEST: usize = 96;

/// `s` as a file name on every system: characters Windows refuses are
/// `%xx`, and a name it reserves or that is too long carries a hash of `s`.
/// Never read back: the file says what it is about.
pub fn file_name_of(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '%') {
            out.push_str(&format!("%{:02x}", c as u32));
        } else {
            out.push(c);
        }
    }
    let stem = out.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt");
    let tag = || hex(&hash(s.to_ascii_lowercase().as_bytes())[..5]);
    if out.len() > LONGEST {
        let mut cut = LONGEST - 11;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        return format!("{}~{}", &out[..cut], tag());
    }
    if reserved || out.is_empty() || out.starts_with(' ') || out.starts_with('.') {
        return format!("~{}~{out}", tag());
    }
    out
}

/// The folder of a game file's edits: its path without what every file
/// shares (`ChaosGame/CookedPCConsole/GameUI_SF.upk` → `GameUI_SF`).
fn folder_of(rel: &str, ext: &str) -> String {
    let short = if rel.len() > COOKED.len() && rel.is_char_boundary(COOKED.len()) && rel[..COOKED.len()].eq_ignore_ascii_case(COOKED) { &rel[COOKED.len()..] } else { rel };
    match short.len().checked_sub(ext.len()).filter(|&n| short.is_char_boundary(n)).map(|n| short.split_at(n)) {
        Some((stem, e)) if e.eq_ignore_ascii_case(ext) => stem.to_string(),
        _ => short.to_string(),
    }
}

fn rel_of(folder: &str, ext: &str) -> String {
    let top = folder.split('/').next().unwrap_or("");
    if folder.contains('/') && (top.eq_ignore_ascii_case("ChaosGame") || top.eq_ignore_ascii_case("Engine")) {
        format!("{folder}{ext}")
    } else {
        format!("{COOKED}{folder}{ext}")
    }
}

/// What a file of `edits/` changes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Target {
    /// Objects of a game package (its path in the game).
    Package(String),
    /// Rows of a marshal document (`assembly`, `INT`, …).
    Table(String),
    /// Sounds of a Wwise package (its path in the game).
    Sounds(String),
    /// A package kept whole, at a path in the game folder.
    WholeGame(String),
    /// A package kept whole, at a path in the project folder.
    WholeProject(String),
    /// A package from outside both: `<hash>-<name>`.
    WholeOutside(String),
}

pub fn object_file(rel: &str, object: &str) -> String {
    format!("{EDITS}/objects/{}/{}.tdelta", folder_of(rel, ".upk"), file_name_of(object))
}

pub fn row_file(doc: &str, table: &str, key: &str) -> String {
    format!("{EDITS}/tables/{}/{}/{}.json", file_name_of(doc), file_name_of(table), file_name_of(key))
}

pub fn header_file(doc: &str) -> String {
    format!("{EDITS}/tables/{}/header.json", file_name_of(doc))
}

pub fn sound_file(rel: &str, media: u32) -> String {
    format!("{EDITS}/sounds/{}/{media}.wem", folder_of(rel, ".pck"))
}

pub fn whole_file(t: &Target) -> String {
    match t {
        Target::WholeGame(rel) => format!("{EDITS}/whole/game/{rel}"),
        Target::WholeProject(rel) => format!("{EDITS}/whole/project/{rel}"),
        Target::WholeOutside(name) => format!("{EDITS}/whole/outside/{name}"),
        _ => unreachable!("not a whole file"),
    }
}

/// What `path` (relative to the project, with `/`) changes; `None` for a
/// file that is not one of ours.
pub fn target_of(path: &str) -> Option<Target> {
    let rest = path.strip_prefix(EDITS)?.strip_prefix('/')?;
    let (kind, rest) = rest.split_once('/')?;
    match kind {
        "objects" => {
            let (folder, leaf) = rest.rsplit_once('/')?;
            leaf.ends_with(".tdelta").then(|| Target::Package(rel_of(folder, ".upk")))
        }
        "tables" => {
            let (doc, leaf) = rest.split_once('/')?;
            leaf.ends_with(".json").then(|| Target::Table(doc.to_string()))
        }
        "sounds" => {
            let (folder, leaf) = rest.rsplit_once('/')?;
            leaf.ends_with(".wem").then(|| Target::Sounds(rel_of(folder, ".pck")))
        }
        "whole" => {
            let (place, rel) = rest.split_once('/')?;
            match place {
                "game" => Some(Target::WholeGame(rel.to_string())),
                "project" => Some(Target::WholeProject(rel.to_string())),
                "outside" => Some(Target::WholeOutside(rel.to_string())),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A path from a project file stays inside the folder it is relative to:
/// projects come from other people.
pub fn is_inside(rel: &str) -> bool {
    !rel.is_empty() && !rel.contains('\\') && !rel.contains(':') && rel.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
}

/// `rel` under `root`, one component at a time.
pub fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c))
}

// ----------------------------------------------------------------------------
// Text
// ----------------------------------------------------------------------------

/// JSON as it is kept in a project: indented, one value per line.
pub fn text(v: &J) -> Vec<u8> {
    let mut b = serde_json::to_vec_pretty(v).unwrap_or_default();
    b.push(b'\n');
    b
}

/// Keys in order, at every level: a table that several computers write.
pub fn sorted(v: &J) -> J {
    match v {
        J::Object(m) => {
            let m: BTreeMap<&String, &J> = m.iter().collect();
            J::Object(m.into_iter().map(|(k, v)| (k.clone(), sorted(v))).collect())
        }
        J::Array(a) => J::Array(a.iter().map(sorted).collect()),
        v => v.clone(),
    }
}

/// Reads JSON of a project, telling git's conflict markers from a typo.
pub fn parse(bytes: &[u8]) -> std::result::Result<J, String> {
    serde_json::from_slice(bytes).map_err(|e| if has_markers(bytes) { "git could not merge this file: choose a version first".to_string() } else { format!("not readable: {e}") })
}

pub fn has_markers(bytes: &[u8]) -> bool {
    let start = |m: &[u8]| bytes.starts_with(m) || memchr::memmem::find(bytes, &[b"\n", m].concat()).is_some();
    start(b"<<<<<<< ") && start(b">>>>>>> ")
}

// ----------------------------------------------------------------------------
// Size
// ----------------------------------------------------------------------------

/// An object's file at least this big is compressed: smaller ones are left to
/// git, which stores a change of them as a difference.
const PACK_MIN: usize = 256 << 10;
const ZSTD: &[u8; 4] = b"\x28\xB5\x2F\xFD";
/// More than any package holds: a project is somebody else's file.
const UNPACK_MAX: u64 = 4 << 30;
/// GitHub refuses a file over this.
pub const TOO_BIG: usize = 100_000_000;

/// The bytes of the file `rel` for `content`. Files are compared by content:
/// another compressor version is not a change.
pub fn pack(rel: &str, content: Vec<u8>) -> Vec<u8> {
    if !rel.ends_with(".tdelta") || content.len() < PACK_MIN {
        return content;
    }
    let packed = (|| -> std::io::Result<Vec<u8>> {
        let mut c = zstd::bulk::Compressor::new(6)?;
        c.long_distance_matching(true)?;
        c.compress(&content)
    })();
    match packed {
        Ok(p) if p.len() < content.len() => p,
        _ => content,
    }
}

/// The content of a file of a project.
pub fn unpack(rel: &str, bytes: Vec<u8>) -> Result<Vec<u8>> {
    if !rel.ends_with(".tdelta") || !bytes.starts_with(ZSTD) {
        return Ok(bytes);
    }
    let bad = |e: std::io::Error| Error::Format(format!("{rel}: {e}"));
    let mut d = zstd::stream::read::Decoder::new(bytes.as_slice()).map_err(bad)?;
    d.window_log_max(31).map_err(bad)?;
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(&mut d, UNPACK_MAX + 1), &mut out).map_err(bad)?;
    if out.len() as u64 > UNPACK_MAX {
        return Err(Error::Format(format!("{rel}: too big")));
    }
    Ok(out)
}

// ----------------------------------------------------------------------------
// Rows
// ----------------------------------------------------------------------------

/// A marshal delta as one file per row (and one for the header fields).
pub fn split_rows(doc: &str, d: &Delta) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    if let Some(h) = d.header["header"].as_object().filter(|h| !h.is_empty()) {
        out.push((header_file(doc), text(&json!({ "header": h }))));
    }
    for t in d.header["tables"].as_array().into_iter().flatten() {
        let table = t["table"].as_str().unwrap_or("");
        for op in t["ops"].as_array().into_iter().flatten() {
            let key = op["key"].as_str().unwrap_or("");
            let mut v = Map::new();
            v.insert("table".into(), json!(table));
            v.insert("keyColumn".into(), t["key"].clone());
            v.insert("key".into(), json!(key));
            v.insert("op".into(), op["op"].clone());
            for k in ["base", "row"] {
                if let Some(x) = op.get(k) {
                    v.insert(k.into(), x.clone());
                }
            }
            out.push((row_file(doc, table, key), text(&J::Object(v))));
        }
    }
    out
}

/// The rows' files as one marshal delta for `target`: tables by name, rows
/// by id (added rows are appended in that order), deletes last.
pub fn join_rows(target: &str, files: &[(String, J)]) -> Result<Delta> {
    let mut header = Map::new();
    let mut tables: BTreeMap<String, (J, Vec<J>)> = BTreeMap::new();
    for (path, v) in files {
        if let Some(h) = v["header"].as_object() {
            header.extend(h.clone());
            continue;
        }
        let (Some(table), Some(key), Some(op)) = (v["table"].as_str(), v["key"].as_str(), v["op"].as_str()) else {
            return Err(Error::Format(format!("{path} is not a table row")));
        };
        if op != "delete" && !v["row"].is_object() {
            return Err(Error::Format(format!("{path} has no row")));
        }
        let t = tables.entry(table.to_string()).or_insert_with(|| (v["keyColumn"].clone(), Vec::new()));
        if t.0 != v["keyColumn"] {
            return Err(Error::Format(format!("{path}: its table is keyed by {}, not {}", t.0, v["keyColumn"])));
        }
        let mut o = Map::new();
        o.insert("op".into(), json!(op));
        o.insert("key".into(), json!(key));
        for k in ["base", "row"] {
            if let Some(x) = v.get(k) {
                o.insert(k.into(), x.clone());
            }
        }
        t.1.push(J::Object(o));
    }
    let order = |o: &J| {
        let k = o["key"].as_str().unwrap_or("");
        (o["op"] == "delete", k.trim_start_matches('#').parse::<u64>().unwrap_or(u64::MAX), k.to_string())
    };
    let tables: Vec<J> = tables
        .into_iter()
        .map(|(name, (key, mut ops))| {
            ops.sort_by_cached_key(order);
            json!({ "table": name, "key": key, "ops": ops })
        })
        .collect();
    let header = json!({ "format": "tdelta", "version": crate::delta::VERSION, "kind": "mcts", "target": target, "header": header, "tables": tables });
    Ok(Delta { header, ..Default::default() })
}

// ----------------------------------------------------------------------------
// Merging
// ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Mine,
    Theirs,
}

impl Side {
    pub fn parse(v: &J) -> Option<Side> {
        match v.as_str()? {
            "mine" => Some(Side::Mine),
            "theirs" => Some(Side::Theirs),
            _ => None,
        }
    }
}

/// A value both sides changed, by its place in the file (`/row/PRICE`).
#[derive(Clone, Debug, PartialEq)]
pub struct Clash {
    pub at: String,
    pub base: Option<J>,
    pub mine: Option<J>,
    pub theirs: Option<J>,
}

impl Clash {
    pub fn json(&self) -> J {
        json!({ "at": self.at, "base": self.base, "mine": self.mine, "theirs": self.theirs })
    }
}

/// Whether two lists hold the same things in the same order, by their IDs: the
/// rows inside a row (a card's effects). Then they merge field by field too.
fn same_things(a: &[J], b: &[J]) -> bool {
    let ids = |v: &J| -> Option<Vec<(String, J)>> {
        let ids: Vec<_> = v.as_object()?.iter().filter(|(k, _)| k.ends_with("_ID")).map(|(k, v)| (k.clone(), v.clone())).collect();
        (!ids.is_empty()).then_some(ids)
    };
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| ids(a).is_some_and(|i| Some(i) == ids(b)))
}

/// Three-way merge of JSON: objects field by field, lists of the same things
/// one by one, anything else as a whole. `choose` answers for a place both changed; without an answer it is
/// returned as a clash and holds my value.
pub fn merge3(base: Option<&J>, mine: Option<&J>, theirs: Option<&J>, at: &str, choose: &dyn Fn(&str) -> Option<Side>, clashes: &mut Vec<Clash>) -> Option<J> {
    if mine == theirs || base == theirs {
        return mine.cloned();
    }
    if base == mine {
        return theirs.cloned();
    }
    if let (Some(J::Object(m)), Some(J::Object(t))) = (mine, theirs) {
        let empty = Map::new();
        let b = match base {
            Some(J::Object(b)) => b,
            _ => &empty,
        };
        // My order, with what only they have after the field it follows there.
        let mut keys: Vec<&String> = m.keys().collect();
        let mut after: Option<&String> = None;
        for k in t.keys() {
            if !m.contains_key(k) {
                let place = after.and_then(|a| keys.iter().position(|x| *x == a)).map(|p| p + 1).unwrap_or(0);
                keys.insert(place, k);
            }
            after = Some(k);
        }
        let mut out = Map::new();
        for k in keys {
            if let Some(v) = merge3(b.get(k), m.get(k), t.get(k), &format!("{at}/{k}"), choose, clashes) {
                out.insert(k.clone(), v);
            }
        }
        return Some(J::Object(out));
    }
    if let (Some(J::Array(m)), Some(J::Array(t))) = (mine, theirs) {
        let b = base.and_then(J::as_array);
        // A base with other things in it: one of us may have moved or replaced some.
        if same_things(m, t) && b.is_none_or(|b| same_things(b, m)) {
            return Some(J::Array((0..m.len()).filter_map(|i| merge3(b.map(|b| &b[i]), m.get(i), t.get(i), &format!("{at}/{i}"), choose, clashes)).collect()));
        }
    }
    match choose(at) {
        Some(Side::Mine) => mine.cloned(),
        Some(Side::Theirs) => theirs.cloned(),
        None => {
            clashes.push(Clash { at: at.to_string(), base: base.cloned(), mine: mine.cloned(), theirs: theirs.cloned() });
            mine.cloned()
        }
    }
}

/// How the two versions of one file go together.
#[derive(Clone, Debug, PartialEq)]
pub enum Merged {
    /// The file, or no file.
    Done(Option<Vec<u8>>),
    /// Places both changed; none: the file as a whole.
    Ask(Vec<Clash>),
}

/// Merge a text file of a project (`project.json`, a table row). Answers in
/// `take`: a side for the file, or an object of sides by place.
pub fn merge_text(base: Option<&[u8]>, mine: Option<&[u8]>, theirs: Option<&[u8]>, take: &J) -> Merged {
    if mine == theirs || base == theirs {
        return Merged::Done(mine.map(<[u8]>::to_vec));
    }
    if base == mine {
        return Merged::Done(theirs.map(<[u8]>::to_vec));
    }
    match Side::parse(take) {
        Some(Side::Mine) => return Merged::Done(mine.map(<[u8]>::to_vec)),
        Some(Side::Theirs) => return Merged::Done(theirs.map(<[u8]>::to_vec)),
        None => {}
    }
    let read = |b: Option<&[u8]>| b.and_then(|b| parse(b).ok());
    let (Some(m), Some(t)) = (read(mine), read(theirs)) else { return Merged::Ask(Vec::new()) };
    // A row one changed and the other deleted is not merged by its fields.
    if m["op"] != t["op"] && (m["op"] == "delete" || t["op"] == "delete") {
        return Merged::Ask(Vec::new());
    }
    let b = read(base);
    // Whose game file an edit was last made on is not a question for anybody.
    let mut clashes = Vec::new();
    let v = merge3(b.as_ref(), Some(&m), Some(&t), "", &|at| if at.starts_with("/originals/") { Some(Side::Mine) } else { Side::parse(&take[at]) }, &mut clashes);
    if clashes.is_empty() { Merged::Done(v.map(|v| text(&v))) } else { Merged::Ask(clashes) }
}

// ----------------------------------------------------------------------------
// The folder
// ----------------------------------------------------------------------------

/// Objects up to this size are remembered as the base of a merge.
const SMALL: usize = 256 << 10;

/// What the Studio knows of an open project's files.
#[derive(Default)]
pub struct Store {
    pub dir: PathBuf,
    /// Every file as last read or written.
    pub seen: BTreeMap<String, Hash>,
    /// The small files' contents then: the base of a merge.
    pub seen_bytes: HashMap<String, Vec<u8>>,
    /// What the edits generate for a file that stands for the same thing in
    /// other bytes (another Studio version wrote it, another game version is
    /// compared with): not a change.
    pub alias: HashMap<String, Hash>,
    /// Files whose edit could not be applied here: never written or deleted.
    pub held: BTreeSet<String>,
    /// Hashes by path, size and time, so an unchanged folder is not read again.
    stamps: HashMap<String, (u64, Option<std::time::SystemTime>, Hash)>,
}

impl Store {
    pub fn new(dir: &Path) -> Store {
        Store { dir: dir.to_path_buf(), ..Default::default() }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        under(&self.dir, rel)
    }

    /// The content of a file ([`unpack`]).
    pub fn read(&self, rel: &str) -> Result<Vec<u8>> {
        unpack(rel, std::fs::read(self.path(rel)).map_err(|e| Error::Format(format!("{rel}: {e}")))?)
    }

    /// Every edit file (and `project.json`) on disk now, by hash. Files that
    /// are not ours are left out, links are not followed.
    pub fn scan(&mut self) -> Result<BTreeMap<String, Hash>> {
        fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf, std::fs::Metadata)>) -> std::io::Result<()> {
            let rd = match std::fs::read_dir(dir) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                rd => rd?,
            };
            for e in rd {
                let e = e?;
                let name = e.file_name().to_string_lossy().to_string();
                let rel = format!("{rel}/{name}");
                let m = e.metadata()?;
                if m.is_dir() {
                    walk(&e.path(), &rel, out)?;
                } else if m.is_file() {
                    out.push((rel, e.path(), m));
                }
            }
            Ok(())
        }
        let mut files = Vec::new();
        walk(&self.dir.join(EDITS), EDITS, &mut files)?;
        files.retain(|(rel, ..)| target_of(rel).is_some());
        let own = self.dir.join(FILE);
        if let Ok(m) = std::fs::metadata(&own) {
            files.push((FILE.to_string(), own, m));
        }
        let known = &self.stamps;
        let hashed = crate::delta::parallel_map(&files, |(rel, path, m)| -> Result<Hash> {
            match known.get(rel) {
                Some((len, time, h)) if *len == m.len() && *time == m.modified().ok() && time.is_some() => Ok(*h),
                // A file that does not unpack is still a file: its edit is named when it is loaded.
                _ => {
                    let b = std::fs::read(path).map_err(|e| Error::Format(format!("{rel}: {e}")))?;
                    let raw = hash(&b);
                    Ok(unpack(rel, b).map_or(raw, |c| hash(&c)))
                }
            }
        });
        let mut out = BTreeMap::new();
        let mut stamps = HashMap::new();
        for ((rel, _, m), h) in files.into_iter().zip(hashed) {
            let h = h?;
            stamps.insert(rel.clone(), (m.len(), m.modified().ok(), h));
            out.insert(rel, h);
        }
        self.stamps = stamps;
        Ok(out)
    }

    /// Remember `rel` as it is now (`None`: gone).
    pub fn note(&mut self, rel: &str, content: Option<&[u8]>) {
        self.alias.remove(rel);
        self.held.remove(rel);
        self.seen_bytes.remove(rel);
        match content {
            Some(b) => {
                self.seen.insert(rel.to_string(), hash(b));
                if rel.ends_with(".json") || b.len() <= SMALL {
                    self.seen_bytes.insert(rel.to_string(), b.to_vec());
                }
            }
            None => {
                self.seen.remove(rel);
            }
        }
    }

    /// Write `rel` whole or not at all, and remember it.
    pub fn write(&mut self, rel: &str, content: &[u8]) -> Result<()> {
        self.write_packed(rel, &pack(rel, content.to_vec()), hash(content))
    }

    /// [`Store::write`] of a file already packed, whose content hashes to `h`.
    pub fn write_packed(&mut self, rel: &str, packed: &[u8], h: Hash) -> Result<()> {
        let path = self.path(rel);
        write_file(&path, packed).map_err(|e| Error::Format(format!("{rel}: {e}")))?;
        self.stamps.remove(rel);
        if let Ok(m) = std::fs::metadata(&path) {
            self.stamps.insert(rel.to_string(), (m.len(), m.modified().ok(), h));
        }
        // A packed file is over the size kept as a merge's base.
        let small = packed.len() <= SMALL && !packed.starts_with(ZSTD);
        self.note(rel, small.then_some(packed));
        self.seen.insert(rel.to_string(), h);
        Ok(())
    }

    /// Delete `rel` and the folders it leaves empty.
    pub fn remove(&mut self, rel: &str) -> Result<()> {
        let path = self.path(rel);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(Error::Format(format!("{rel}: {e}"))),
            _ => {}
        }
        let top = self.dir.join(EDITS);
        let mut dir = path.parent();
        // `remove_dir` only takes an empty folder.
        while let Some(d) = dir.filter(|d| d.starts_with(&top) && std::fs::remove_dir(d).is_ok()) {
            dir = d.parent();
        }
        self.stamps.remove(rel);
        self.note(rel, None);
        Ok(())
    }

    /// Whether the open edits changed `rel` since it was last read or written.
    pub fn mine_changed(&self, rel: &str, mine: Option<&Hash>) -> bool {
        match (mine, self.seen.get(rel)) {
            (Some(m), s) => s != Some(m) && self.alias.get(rel) != Some(m),
            (None, Some(_)) => !self.held.contains(rel),
            (None, None) => false,
        }
    }
}

/// Write a file through a temporary one next to it.
pub fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

const GITIGNORE: &str = "# Tempest Studio: this computer's state, and what the project builds.\n/.studio/\n/builds/\n*.tmp\n*.twrk\n*.twrk.bak*\n";
const GITATTRIBUTES: &str = "# Tempest Studio: edits keep their exact bytes on every system.\n* text=auto\n/project.json text eol=lf\n/edits/** -text\n/edits/tables/**/*.json text eol=lf diff\n/edits/**/*.tdelta binary\n/edits/**/*.wem binary\n/edits/whole/** binary\n*.upk binary\n*.dll binary\n*.png binary\n";

/// The files git reads, unless the project already has its own.
pub fn write_git_files(dir: &Path) -> std::io::Result<()> {
    for (name, content) in [(".gitignore", GITIGNORE), (".gitattributes", GITATTRIBUTES)] {
        let f = dir.join(name);
        if !f.exists() {
            write_file(&f, content.as_bytes())?;
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------------
// Paths of the details
// ----------------------------------------------------------------------------

/// `path` as the project keeps it: relative (with `/`) inside its folder,
/// else as it is.
pub fn portable_path(dir: &Path, path: &str) -> String {
    let p = Path::new(path);
    let rel = p.strip_prefix(dir).map(Path::to_path_buf).ok().or_else(|| {
        let (d, p) = (std::fs::canonicalize(dir).ok()?, std::fs::canonicalize(p).ok()?);
        p.strip_prefix(d).map(Path::to_path_buf).ok()
    });
    match rel {
        Some(r) if !r.as_os_str().is_empty() => r.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/"),
        _ => path.to_string(),
    }
}

/// A path on another computer (`\\\\server\\share`). Only looking at one signs
/// Windows in there, so none is taken from a project.
pub fn is_network(path: &str) -> bool {
    path.starts_with(['/', '\\']) && path[1..].starts_with(['/', '\\'])
}

/// The other way: a relative path is in the project folder.
pub fn local_path(dir: &Path, path: &str) -> String {
    let absolute = Path::new(path).is_absolute() || path.starts_with('/') || path.as_bytes().get(1) == Some(&b':');
    if path.is_empty() || absolute || !is_inside(path) { path.to_string() } else { under(dir, path).to_string_lossy().to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_say_what_they_change() {
        let upk = "ChaosGame/CookedPCConsole/GameUI_SF.upk";
        let f = object_file(upk, "hud.Main:x");
        assert_eq!(f, "edits/objects/GameUI_SF/hud.Main%3ax.tdelta");
        assert_eq!(target_of(&f), Some(Target::Package(upk.into())));
        let deep = "ChaosGame/CookedPCConsole/Maps/A.upk";
        assert_eq!(target_of(&object_file(deep, "a")), Some(Target::Package(deep.into())));
        let other = "Engine/Content/B.upk";
        assert_eq!(target_of(&object_file(other, "a")), Some(Target::Package(other.into())));
        assert_eq!(target_of(&sound_file("ChaosGame/CookedPCConsole/English(US)/VO.pck", 7)), Some(Target::Sounds("ChaosGame/CookedPCConsole/English(US)/VO.pck".into())));
        assert_eq!(target_of(&row_file("INT", "DATA_SET", "12")), Some(Target::Table("INT".into())));
        assert_eq!(target_of(&header_file("assembly")), Some(Target::Table("assembly".into())));
        for t in [Target::WholeGame("ChaosGame/x.upk".into()), Target::WholeProject("maps/m.upk".into()), Target::WholeOutside("ab-x.upk".into())] {
            assert_eq!(target_of(&whole_file(&t)), Some(t));
        }
        for other in ["edits/notes.txt", "edits/objects/a.txt", "readme.md", "edits/tables/x"] {
            assert_eq!(target_of(other), None);
        }
    }

    #[test]
    fn names_work_on_windows() {
        for bad in ["CON", "con.a.b", "Aux", "LPT1.x", "COM9", " a", ".git"] {
            let n = file_name_of(bad);
            assert!(n.starts_with('~'), "{bad} → {n}");
        }
        assert_eq!(file_name_of("console.Lpt10"), "console.Lpt10");
        let (a, b) = ("x".repeat(300), format!("{}y", "x".repeat(299)));
        assert!(file_name_of(&a).len() <= LONGEST && file_name_of(&a) != file_name_of(&b));
        assert_ne!(file_name_of("a%3ab"), file_name_of("a:b"));
        // Cut at a character, not inside one.
        file_name_of(&"é".repeat(200));
    }

    #[test]
    fn network_paths_are_known() {
        for p in ["\\\\server\\x", "//server/x", "\\\\?\\C:\\x", "/\\server"] {
            assert!(is_network(p), "{p}");
        }
        for p in ["", "/", "/home/x", "C:\\x", "a/b", "é"] {
            assert!(!is_network(p), "{p}");
        }
    }

    #[test]
    fn paths_stay_inside() {
        assert!(is_inside("ChaosGame/a.upk"));
        for bad in ["", "../a", "a/../../b", "/etc/x", "C:/x", "a\\..\\b", "a//b", "./a"] {
            assert!(!is_inside(bad), "{bad}");
        }
        let d = Path::new("/p/mod");
        assert_eq!(portable_path(d, "/p/mod/assets/icon.png"), "assets/icon.png");
        assert_eq!(portable_path(d, "/elsewhere/icon.png"), "/elsewhere/icon.png");
        assert_eq!(local_path(d, "../../etc/x"), "../../etc/x");
        assert_eq!(local_path(d, "C:/x.png"), "C:/x.png");
    }

    fn merge(b: J, m: J, t: J) -> (J, Vec<String>) {
        let mut c = Vec::new();
        let v = merge3(Some(&b), Some(&m), Some(&t), "", &|_| None, &mut c).unwrap();
        (v, c.into_iter().map(|c| c.at).collect())
    }

    #[test]
    fn fields_merge() {
        let b = json!({ "row": { "a": 1, "b": 2, "c": 3 } });
        let (v, c) = merge(b.clone(), json!({ "row": { "a": 9, "b": 2, "c": 3 } }), json!({ "row": { "a": 1, "b": 2, "n": 5, "c": 4 } }));
        assert!(c.is_empty());
        assert_eq!(v.to_string(), r#"{"row":{"a":9,"b":2,"n":5,"c":4}}"#);
        let (_, c) = merge(b.clone(), json!({ "row": { "a": 9, "b": 2, "c": 3 } }), json!({ "row": { "a": 8, "b": 2, "c": 3 } }));
        assert_eq!(c, ["/row/a"]);
        // Removed by one, changed by the other.
        let (_, c) = merge(b.clone(), json!({ "row": { "a": 1, "b": 2 } }), json!({ "row": { "a": 1, "b": 2, "c": 7 } }));
        assert_eq!(c, ["/row/c"]);
        let (v, c) = merge(b.clone(), json!({ "row": { "a": 1, "b": 2 } }), b);
        assert_eq!((v, c.len()), (json!({ "row": { "a": 1, "b": 2 } }), 0));
    }

    #[test]
    fn rows_in_a_row_merge() {
        let e = |id: u32, v: f64, s: f64| json!({ "EFFECT_ID": id, "VALUE": v, "SCALE": s });
        let of = |l: Vec<J>| json!({ "row": { "E": l } });
        let b = of(vec![e(1, 0.5, 1.0), e(2, 3.0, 1.0)]);
        // Different fields, and different ones of them: both are kept.
        let (v, c) = merge(b.clone(), of(vec![e(1, 2.0, 1.0), e(2, 3.0, 1.0)]), of(vec![e(1, 0.5, 4.0), e(2, 5.0, 1.0)]));
        assert_eq!((v, c.len()), (of(vec![e(1, 2.0, 4.0), e(2, 5.0, 1.0)]), 0));
        // The same one: a question about that value alone.
        let (m, t) = (of(vec![e(1, 2.0, 1.0), e(2, 3.0, 1.0)]), of(vec![e(1, 1.5, 1.0), e(2, 3.0, 1.0)]));
        assert_eq!(merge(b.clone(), m.clone(), t.clone()).1, ["/row/E/0/VALUE"]);
        let mut c = Vec::new();
        assert_eq!(merge3(Some(&b), Some(&m), Some(&t), "", &|at| (at == "/row/E/0/VALUE").then_some(Side::Theirs), &mut c), Some(t.clone()));
        // Without a base too.
        assert_eq!((merge3(None, Some(&m), Some(&t), "", &|_| None, &mut c), c[0].at.as_str(), c.len()), (Some(m.clone()), "/row/E/0/VALUE", 1));
        // One removed, replaced or moved some: the list as a whole.
        for other in [vec![e(1, 0.5, 1.0)], vec![e(1, 0.5, 1.0), e(9, 3.0, 1.0)], vec![e(2, 3.0, 1.0), e(1, 0.5, 1.0)]] {
            assert_eq!(merge(b.clone(), m.clone(), of(other)).1, ["/row/E"]);
        }
        // Both made the same list of something else out of it.
        assert_eq!(merge(b, of(vec![e(7, 1.0, 1.0)]), of(vec![e(7, 2.0, 1.0)])).1, ["/row/E"]);
        // Plain values have no identity.
        assert_eq!(merge(json!([1, 2]), json!([1, 3]), json!([4, 2])).1, [""]);
    }

    #[test]
    fn answers_settle_a_merge() {
        let row = |p: u32, q: u32| text(&json!({ "op": "set", "key": "1", "row": { "P": p, "Q": q } }));
        let (b, m, t) = (row(1, 1), row(2, 5), row(3, 1));
        let Merged::Ask(c) = merge_text(Some(&b), Some(&m), Some(&t), &J::Null) else { panic!() };
        assert_eq!((c.len(), c[0].at.as_str()), (1, "/row/P"));
        assert_eq!(merge_text(Some(&b), Some(&m), Some(&t), &json!({ "/row/P": "theirs" })), Merged::Done(Some(row(3, 5))));
        assert_eq!(merge_text(Some(&b), Some(&m), Some(&t), &json!("mine")), Merged::Done(Some(m.clone())));
        // Deleted by one: a question about the row, and either answer holds.
        assert_eq!(merge_text(Some(&b), None, Some(&t), &J::Null), Merged::Ask(vec![]));
        assert_eq!(merge_text(Some(&b), None, Some(&t), &json!("mine")), Merged::Done(None));
        let del = text(&json!({ "op": "delete", "key": "1" }));
        assert_eq!(merge_text(Some(&b), Some(&del), Some(&t), &J::Null), Merged::Ask(vec![]));
    }

    #[test]
    fn big_files_are_packed() {
        let big: Vec<u8> = (0..PACK_MIN * 4).map(|i| (i / 977) as u8).collect();
        let rel = "edits/objects/A/x.tdelta";
        let p = pack(rel, big.clone());
        assert!(p.len() < big.len() / 10);
        assert_eq!(unpack(rel, p.clone()).unwrap(), big);
        assert!(unpack(rel, p[..p.len() / 2].to_vec()).is_err());
        // Small ones and other files are as they are.
        assert_eq!(pack(rel, big[..1000].to_vec()), big[..1000]);
        assert_eq!(pack("edits/sounds/a/1.wem", big.clone()), big);
        let dir = std::env::temp_dir().join(format!("tempest-project-pack-{}", std::process::id()));
        let mut s = Store::new(&dir);
        s.write(rel, &big).unwrap();
        assert_eq!((s.read(rel).unwrap(), s.seen[rel]), (big.clone(), hash(&big)));
        // Written by another compressor: the same content.
        std::fs::write(s.path(rel), zstd::encode_all(big.as_slice(), 1).unwrap()).unwrap();
        assert_eq!(s.scan().unwrap(), s.seen);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn markers_are_named() {
        let b = b"{\n<<<<<<< HEAD\n\"a\": 1\n=======\n\"a\": 2\n>>>>>>> x\n}";
        assert!(parse(b).unwrap_err().contains("git could not merge"));
        assert!(parse(b"{,}").unwrap_err().contains("not readable"));
    }

    #[test]
    fn rows_split_and_join() {
        let d = Delta {
            header: json!({ "kind": "mcts", "target": "t", "header": { "V": 3 }, "tables": [
                { "table": "B", "key": "B_ID", "ops": [{ "op": "add", "key": "10", "row": { "B_ID": 10 } }, { "op": "add", "key": "9", "row": { "B_ID": 9 } }, { "op": "delete", "key": "2" }] },
                { "table": "A", "key": null, "ops": [{ "op": "set", "key": "#4", "base": "ff", "row": { "x": 1 } }] },
            ] }),
            ..Default::default()
        };
        let files = split_rows("assembly", &d);
        assert_eq!(files.len(), 5);
        let read: Vec<(String, J)> = files.iter().rev().map(|(p, b)| (p.clone(), parse(b).unwrap())).collect();
        let j = join_rows("t", &read).unwrap();
        assert_eq!(j.header["header"], json!({ "V": 3 }));
        let keys: Vec<&str> = j.header["tables"][1]["ops"].as_array().unwrap().iter().map(|o| o["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["9", "10", "2"]);
        // Split again: the same files.
        let mut again = split_rows("assembly", &j);
        let mut files = files;
        again.sort();
        files.sort();
        assert_eq!(files, again);
    }

    #[test]
    fn the_store_sees_who_changed_what() {
        let dir = std::env::temp_dir().join(format!("tempest-project-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Store::new(&dir);
        let f = row_file("assembly", "T", "1");
        s.write(&f, b"{}\n").unwrap();
        std::fs::write(dir.join("edits/notes.txt"), "mine").unwrap();
        assert_eq!(s.scan().unwrap(), s.seen);
        assert!(!s.mine_changed(&f, Some(&hash(b"{}\n"))));
        assert!(s.mine_changed(&f, Some(&hash(b"x"))) && s.mine_changed(&f, None));
        s.alias.insert(f.clone(), hash(b"x"));
        assert!(!s.mine_changed(&f, Some(&hash(b"x"))));
        s.held.insert(f.clone());
        assert!(!s.mine_changed(&f, None));
        std::fs::write(s.path(&f), "{\"a\":1}").unwrap();
        assert_ne!(s.scan().unwrap(), s.seen);
        s.remove(&f).unwrap();
        // Its folders went with it; somebody's own file did not.
        assert!(!dir.join("edits/tables").exists() && dir.join("edits/notes.txt").exists());
        write_git_files(&dir).unwrap();
        std::fs::write(dir.join(".gitignore"), "own").unwrap();
        write_git_files(&dir).unwrap();
        assert_eq!(std::fs::read(dir.join(".gitignore")).unwrap(), b"own");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
