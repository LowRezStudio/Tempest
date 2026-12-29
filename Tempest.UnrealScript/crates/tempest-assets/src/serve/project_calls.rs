//! `project.*`: the edits of the open packages, tables and sounds, to and
//! from the folder of a mod project ([`crate::project`]).
//!
//! Saving and picking up somebody else's changes are one operation
//! (`project.save`): what only the open edits changed is written, what only
//! the disk changed is loaded, and what both changed is merged or returned
//! as a conflict, both versions kept until it is answered.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::*;
use crate::delta::{self, Delta};
use crate::project::{self, file_name_of, hash, under, Hash, Merged, Side, Store, Target};
use crate::split;

const UNDO: &str = "changes from the project folder";

/// One file the open edits write.
#[derive(Clone)]
struct Mine {
    /// Of the content.
    hash: Hash,
    /// As in the file ([`project::pack`]). `None`: the same as on disk (not
    /// held twice in memory).
    packed: Option<Arc<Vec<u8>>>,
}

impl Mine {
    /// `seen`: the project's file, which is not kept when it is this one.
    fn new(seen: &BTreeMap<String, Hash>, path: &str, content: Vec<u8>) -> Mine {
        let hash = hash(&content);
        Mine { hash, packed: (seen.get(path) != Some(&hash)).then(|| Arc::new(project::pack(path, content))) }
    }

    fn content(&self, store: &Store, path: &str) -> Res<Vec<u8>> {
        Ok(match &self.packed {
            Some(b) => project::unpack(path, b.to_vec())?,
            None => {
                if let Ok(content) = store.read(path) {
                    if hash(&content) == self.hash {
                        return Ok(content);
                    }
                }
                // Changed or damaged on disk since: as it was last read.
                store.seen_bytes.get(path).filter(|b| hash(b) == self.hash).cloned().ok_or_else(|| format!("{path} changed while it was read: save again"))?
            }
        })
    }
}

/// Why the edit file `path` cannot be read, if so (git's conflict markers, cut short).
fn damage(store: &Store, path: &str) -> Option<String> {
    let b = match store.read(path) {
        Ok(b) => b,
        Err(e) => return Some(e.to_string()),
    };
    if path.ends_with(".json") {
        project::parse(&b).err()
    } else if path.ends_with(".tdelta") {
        Delta::from_bytes(&b).err().map(|e| if project::has_markers(&b) { "git could not merge this file: choose a version first".into() } else { format!("not readable: {e}") })
    } else {
        None
    }
}

fn mine(seen: &BTreeMap<String, Hash>, path: String, content: Vec<u8>) -> (String, Mine) {
    let m = Mine::new(seen, &path, content);
    (path, m)
}

type Edits = BTreeMap<String, Mine>;

/// What a package's files were made from: its contents, the game's file, the
/// class database, where it is, the record of its original.
type Stamp = ([u8; 32], FileStamp, usize, String, Option<u64>);

#[derive(Default)]
pub(super) struct Project {
    /// Files whose edit could not be used, and why.
    problems: BTreeMap<String, String>,
    store: Store,
    /// Packages from outside the game and the project: name → path here.
    outside: BTreeMap<String, String>,
    /// Each package's files, so a save only compares what changed.
    cache: HashMap<String, (Stamp, Vec<(String, Mine)>, Option<String>)>,
    tables: HashMap<String, ((u64, FileStamp), Vec<(String, Mine)>)>,
    /// Hashes of the game's own files, by path.
    originals: HashMap<String, (FileStamp, String)>,
}

/// What a set of edits is loaded into: files of one slot go in together.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Slot {
    /// A package at a path of the game, of the project, or from elsewhere.
    Game(String),
    Project(String),
    Outside(String),
    Table(String),
    Sounds(String),
}

pub(super) fn slot_of(path: &str) -> Option<Slot> {
    Some(match project::target_of(path)? {
        Target::Package(rel) | Target::WholeGame(rel) => Slot::Game(rel),
        Target::WholeProject(rel) => Slot::Project(rel),
        Target::WholeOutside(name) => Slot::Outside(name),
        Target::Table(doc) => Slot::Table(doc),
        Target::Sounds(rel) => Slot::Sounds(rel),
    })
}

/// The slot in words, for a message.
pub(super) fn label(slot: &Slot) -> String {
    match slot {
        Slot::Game(r) | Slot::Project(r) | Slot::Sounds(r) => r.rsplit('/').next().unwrap_or(r).to_string(),
        Slot::Outside(n) => n.split_once('-').map_or(n.as_str(), |(_, n)| n).to_string(),
        Slot::Table(d) if d == "assembly" => "assembly.dat".into(),
        Slot::Table(d) => format!("Lang_{d}.dat"),
    }
}

/// What loading a slot did.
#[derive(Default)]
struct Put {
    /// The files opened with edits: packages and `.pck`, or documents.
    packages: Vec<String>,
    docs: Vec<String>,
    /// Open packages that have no edits left.
    clean: Vec<String>,
    /// (file, what is wrong with it).
    problems: Vec<(String, String)>,
}

impl Put {
    fn add(&mut self, o: Put) {
        self.packages.extend(o.packages);
        self.docs.extend(o.docs);
        self.clean.extend(o.clean);
        self.problems.extend(o.problems);
    }
}

type Files = Vec<(String, Arc<Vec<u8>>)>;

/// Put a package's edits into `ed`: a whole package first, then the objects.
/// Files that cannot be read are named and left out.
fn put_package(db: &ClassDb, ed: &mut Editor, rel: Option<&str>, files: &Files, problems: &mut Vec<(String, String)>) -> Res<()> {
    let mut parts = Vec::new();
    for (path, bytes) in files {
        if path.ends_with(".tdelta") && rel.is_some() {
            match Delta::from_bytes(bytes) {
                Ok(d) if d.kind() == "upk" && d.ops().len() == 1 && d.target().eq_ignore_ascii_case(rel.unwrap_or("")) => parts.push((path, d)),
                Ok(_) => problems.push((path.clone(), "it is not an edit of this package".into())),
                Err(_) if project::has_markers(bytes) => problems.push((path.clone(), "git could not merge this file: choose a version first".into())),
                Err(e) => problems.push((path.clone(), e.to_string())),
            }
        } else {
            match Package::parse(bytes) {
                Ok(pkg) => ed.replace_package(pkg),
                Err(e) => problems.push((path.clone(), e.to_string())),
            }
        }
    }
    if parts.is_empty() {
        return Ok(());
    }
    // One object in two files (a name's case changed in one of them).
    let mut seen = HashSet::new();
    parts.retain(|(path, d)| {
        let one = seen.insert(d.ops()[0].path.to_ascii_lowercase());
        if !one {
            problems.push(((*path).clone(), "another file edits the same object".into()));
        }
        one
    });
    let parts: Vec<Delta> = parts.into_iter().map(|(_, d)| d).collect();
    let a = delta::apply(db, ed, &split::join(db, &parts)?, delta::Phase::All)?;
    let folder = files[0].0.clone();
    problems.extend(a.warnings.into_iter().map(|w| (folder.clone(), w)));
    Ok(())
}

/// Two edits of an object that say the same thing (the game's own version of
/// the object, `base`, aside: another game version is not an edit).
fn same_object(db: &ClassDb, a: &[u8], b: &[u8]) -> bool {
    let read = |b: &[u8]| -> Option<(J, Option<[u8; 16]>)> {
        let d = Delta::from_bytes(b).ok()?;
        let mut op = d.header["ops"].get(0)?.clone();
        op.as_object_mut()?.shift_remove("base");
        let payload = match op.get("export") {
            Some(_) => {
                let pkg = Package::parse(&d.image).ok()?;
                delta::canonical(db, &pkg, package_layout(&pkg), 0)
            }
            None => None,
        };
        Some((json!([op, d.target()]), payload))
    };
    matches!((read(a), read(b)), (Some(a), Some(b)) if a == b)
}

fn same_row(a: &[u8], b: &[u8]) -> bool {
    let read = |b: &[u8]| {
        let mut v = project::parse(b).ok()?;
        v.as_object_mut()?.shift_remove("base");
        Some(v)
    };
    matches!((read(a), read(b)), (Some(a), Some(b)) if a == b)
}

/// The properties a `patch` changes and those it removes; `None` for any other edit.
type Keys = BTreeSet<(String, i64)>;
fn patched(db: &ClassDb, d: &Delta) -> Option<(Keys, Keys)> {
    let patch = d.ops().into_iter().next()?.patch?;
    let pkg = Package::parse(&d.image).ok()?;
    let Parsed::Object(o) = parse_export(db, &pkg, package_layout(&pkg), 0, pkg.export_data.first()?) else { return None };
    let changed = o.properties.iter().map(|p| (pkg.name_str(p.name.index).to_ascii_lowercase(), p.array_index as i64)).collect();
    let removed = patch["remove"].as_array().into_iter().flatten().filter_map(|r| Some((r[0].as_str()?.to_ascii_lowercase(), r[1].as_i64()?))).collect();
    Some((changed, removed))
}

/// Packages over this are not merged object by object: every step is a copy.
const COMBINE_MAX: usize = 512 << 20;

/// Both edits of one object as one, when they change different properties (or
/// different parts of a movie, different objects of a reference list): what
/// each changed since `base`, one over the other. `Some(None)`: nothing is
/// left of the edits. `None`: somebody has to choose.
fn combine(db: &ClassDb, original: &Package, base: Option<&[u8]>, mine: &[u8], theirs: &[u8]) -> Option<Option<Vec<u8>>> {
    if original.export_data.iter().map(Vec::len).sum::<usize>() > COMBINE_MAX {
        return None;
    }
    let clean = |a: &delta::Applied| a.warnings.is_empty() && a.drift.is_empty();
    let with = |part: &[u8]| -> Option<Package> {
        let mut ed = Editor::from_package(db, original.package_name(), original.clone());
        let a = delta::apply(db, &mut ed, &Delta::from_bytes(part).ok()?, delta::Phase::All).ok()?;
        clean(&a).then_some(ed.pkg)
    };
    let target = Delta::from_bytes(mine).ok()?.target().to_string();
    let shared = match base {
        Some(b) => with(b)?,
        None => original.clone(),
    };
    let since = |part: &[u8], from: &Package| -> Option<Delta> {
        let options = delta::CreateOptions { fast: true, ..Default::default() };
        let (d, w) = delta::create_with(db, delta::Base::Package(from), &with(part)?, &target, options).ok()?;
        (w.is_empty() && d.ops().len() == 1).then_some(d)
    };
    let (m, t) = (since(mine, &shared)?, since(theirs, &shared)?);
    // One removes a property the other changes: applying them would not say.
    let ((mc, mr), (tc, tr)) = (patched(db, &m)?, patched(db, &t)?);
    if !mr.is_disjoint(&tc) || !tr.is_disjoint(&mc) {
        return None;
    }
    // Over the shared version, so that names keep their numbers in both.
    let mut ed = Editor::from_package(db, original.package_name(), shared.clone());
    let a = delta::apply(db, &mut ed, &t, delta::Phase::All).ok()?;
    if !clean(&a) {
        return None;
    }
    let a = delta::apply_with(db, &mut ed, &m, delta::Phase::All, Some(&shared)).ok()?;
    // That the object is not the shared one any more is the point here.
    if !a.warnings.is_empty() || !a.conflicts.is_empty() {
        return None;
    }
    let (d, w) = delta::create_with(db, delta::Base::Package(original), &ed.pkg, &target, delta::CreateOptions { fast: true, ..Default::default() }).ok()?;
    if !w.is_empty() {
        return None;
    }
    if d.ops().is_empty() {
        return Some(None);
    }
    let parts = split::split(db, &d).ok()?;
    (parts.len() == 1).then(|| Some(split::part_bytes(&parts[0])))
}

/// A conflict as the Studio shows it.
pub(super) fn describe(path: &str, mine: Option<&[u8]>, theirs: Option<&[u8]>) -> J {
    let slot = slot_of(path);
    let file = slot.as_ref().map(label).unwrap_or_default();
    let any = mine.or(theirs).unwrap_or(&[]);
    let mut v = match slot {
        Some(Slot::Table(_)) => {
            let r = project::parse(any).unwrap_or(J::Null);
            let name = ["REFERENCE_NAME", "NAME", "TEXT", "MSG_TEXT"].iter().find_map(|k| r["row"][*k].as_str().filter(|s| !s.is_empty()));
            json!({ "kind": "row", "name": format!("{} {}", r["table"].as_str().unwrap_or("header").trim_start_matches("DATA_SET_"), r["key"].as_str().unwrap_or("")).trim(), "detail": name })
        }
        Some(Slot::Sounds(_)) => json!({ "kind": "sound", "name": path.rsplit('/').next().unwrap_or("").trim_end_matches(".wem") }),
        Some(_) if path.ends_with(".tdelta") => {
            let op = Delta::from_bytes(any).ok().and_then(|d| d.ops().into_iter().next());
            json!({ "kind": "object", "name": op.as_ref().map(|o| o.path.clone()).unwrap_or_else(|| path.to_string()), "detail": op.map(|o| o.class) })
        }
        Some(_) => json!({ "kind": "package", "name": file }),
        None if path == project::FILE => json!({ "kind": "details", "name": "Mod details" }),
        None => json!({ "kind": "file", "name": path }),
    };
    let change = |b: Option<&[u8]>| -> &'static str {
        let Some(b) = b else { return "none" };
        let op = if path.ends_with(".tdelta") { Delta::from_bytes(b).ok().and_then(|d| d.ops().first().map(|o| o.op.clone())) } else { project::parse(b).ok().and_then(|v| v["op"].as_str().map(str::to_string)) };
        match op.as_deref() {
            Some("delete") => "deleted",
            Some("add") => "added",
            _ => "changed",
        }
    };
    v["path"] = json!(path);
    v["file"] = json!(file);
    v["mine"] = json!(change(mine));
    v["theirs"] = json!(change(theirs));
    v
}

/// How a file both changed goes together, whatever it holds.
fn merge_edit(db: &ClassDb, original: impl FnOnce() -> Option<Package>, path: &str, base: Option<&[u8]>, mine: Option<&[u8]>, theirs: Option<&[u8]>, take: &J) -> Merged {
    if path == project::FILE || matches!(project::target_of(path), Some(Target::Table(_))) {
        return project::merge_text(base, mine, theirs, take);
    }
    let own = |b: Option<&[u8]>| Merged::Done(b.map(<[u8]>::to_vec));
    if mine == theirs || base == theirs {
        return own(mine);
    }
    if base == mine {
        return own(theirs);
    }
    match Side::parse(take) {
        Some(Side::Mine) => return own(mine),
        Some(Side::Theirs) => return own(theirs),
        None => {}
    }
    if let (true, Some(m), Some(t)) = (path.ends_with(".tdelta"), mine, theirs) {
        if same_object(db, m, t) {
            return own(theirs);
        }
        if let Some(b) = original().and_then(|o| combine(db, &o, base, m, t)) {
            return Merged::Done(b);
        }
    }
    Merged::Ask(Vec::new())
}

impl Server {
    /// The path here of a package of the project.
    pub(super) fn project_path(&self, slot: &Slot) -> Res<PathBuf> {
        let root = crate::twrk::game_root(self.dir()?);
        let inside = |rel: &str| if project::is_inside(rel) { Ok(()) } else { Err(format!("{rel} is not a path inside the project")) };
        Ok(match slot {
            Slot::Game(rel) | Slot::Sounds(rel) => {
                inside(rel)?;
                under(&root, rel)
            }
            Slot::Project(rel) => {
                inside(rel)?;
                under(&self.project.store.dir, rel)
            }
            Slot::Outside(name) => PathBuf::from(self.project.outside.get(name).ok_or_else(|| format!("{} is not part of the game: it is on the computer of whoever added it", label(slot)))?),
            Slot::Table(doc) => self.mcts()?.doc(doc)?.path.clone(),
        })
    }

    /// The slot of an open package.
    fn package_slot(&mut self, root: &Path, path: &Path) -> Slot {
        use crate::twrk::relative;
        if let Some(rel) = relative(&self.project.store.dir, path) {
            return Slot::Project(rel);
        }
        if let Some(rel) = relative(root, path) {
            // As the project spells it, when another copy of the game does otherwise.
            let known = self.project.store.seen.keys().find_map(|p| match slot_of(p) {
                Some(Slot::Game(r)) if r.eq_ignore_ascii_case(&rel) => Some(r),
                _ => None,
            });
            return Slot::Game(known.unwrap_or(rel));
        }
        let full = path.to_string_lossy().to_string();
        let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let name = format!("{}-{}", project::hex(&hash(full.as_bytes())[..4]), file_name_of(&file));
        self.project.outside.insert(name.clone(), full);
        Slot::Outside(name)
    }

    /// Every file the open edits write, and why some are stored whole. The
    /// second list names files to leave as they are: edits this session does
    /// not hold (they were written into the game folder).
    fn project_edits(&mut self) -> Res<(Edits, BTreeSet<String>, Vec<String>)> {
        let root = crate::twrk::game_root(self.dir()?);
        let db = self.db()?;
        let mut out = Edits::new();
        let mut keep = BTreeSet::new();
        let mut warnings = Vec::new();

        // Packages with edits, and those of the project written into the game folder.
        let mut keys: Vec<String> = self.editors.iter().filter(|(_, e)| e.is_dirty()).map(|(k, _)| k.clone()).collect();
        keys.sort();
        let mut slots: Vec<(Slot, PathBuf, bool)> = Vec::new();
        for k in &keys {
            let path = PathBuf::from(k);
            slots.push((self.package_slot(&root, &path), path, true));
        }
        let project_slots: BTreeSet<Slot> = self.project.store.seen.keys().filter_map(|p| slot_of(p)).collect();
        for s in &project_slots {
            if !matches!(s, Slot::Game(_)) || slots.iter().any(|(o, ..)| o == s) {
                continue;
            }
            if let Ok(path) = self.project_path(s) {
                if path.exists() && !crate::basestore::is_new(&path) && crate::basestore::read(&path).is_some() {
                    slots.push((s.clone(), path, false));
                }
            }
        }
        struct Job {
            key: String,
            stamp: Stamp,
            bytes: Vec<u8>,
            path: PathBuf,
            rel: String,
            record: Option<J>,
        }
        let mut jobs = Vec::new();
        let mut order: Vec<String> = Vec::new();
        for (slot, path, open) in slots {
            let k = key(&path.to_string_lossy());
            let k = if open { path.to_string_lossy().to_string() } else { k };
            let record = crate::basestore::read(&path).filter(|r| r["exports"].is_object());
            let recorded = record.as_ref().and_then(|r| r["recorded"].as_u64());
            let bytes = if open {
                self.editors.get_mut(&k).unwrap().bytes_uncompressed()
            } else {
                match PackageFile::open(&path).and_then(|f| f.load()) {
                    Ok(mut p) => p.to_bytes(&WriteOptions { compress: false, obscure: false }),
                    Err(_) => {
                        keep.extend(self.project.store.seen.keys().filter(|f| slot_of(f).as_ref() == Some(&slot)).cloned());
                        continue;
                    }
                }
            };
            let stamp: Stamp = (Sha256::digest(&bytes).into(), file_stamp(&path), db as *const ClassDb as usize, format!("{slot:?}"), recorded);
            order.push(k.clone());
            if let Some((s, ..)) = self.project.cache.get_mut(&k) {
                // Saved into the game folder as it was: only a record of the
                // original is left to compare with, and it says less.
                let written = s.0 == stamp.0 && s.3 == stamp.3 && s.4.is_none() && recorded.is_some();
                if *s == stamp || written {
                    *s = stamp;
                    continue;
                }
            }
            let script = Package::parse(&bytes).is_ok_and(|p| p.summary.package_flags & pkgf::CONTAINS_SCRIPT != 0);
            match &slot {
                Slot::Game(rel) if !script && path.exists() && !crate::basestore::is_new(&path) => jobs.push(Job { key: k, stamp, bytes, path, rel: rel.clone(), record }),
                _ => {
                    let target = match slot {
                        Slot::Game(r) => Target::WholeGame(r),
                        Slot::Project(r) => Target::WholeProject(r),
                        Slot::Outside(n) => Target::WholeOutside(n),
                        _ => unreachable!("a package"),
                    };
                    let bytes = if open { self.editors.get_mut(&k).unwrap().bytes() } else { std::fs::read(&path)? };
                    let file = mine(&self.project.store.seen, project::whole_file(&target), bytes);
                    self.project.cache.insert(k, (stamp, vec![file], None));
                }
            }
        }
        // One package at a time (each uses every core): two copies of a map are big.
        for job in jobs {
            let seen = &self.project.store.seen;
            let made = (|| -> Result<Vec<(String, Mine)>, String> {
                let edited = Package::parse(&job.bytes).map_err(|e| e.to_string())?;
                let options = delta::CreateOptions { fast: true, ..Default::default() };
                let (d, w) = match &job.record {
                    Some(r) => delta::create_with(db, delta::Base::Digest(r), &edited, &job.rel, options),
                    None => {
                        let base = PackageFile::open(&job.path).and_then(|f| f.load()).map_err(|e| e.to_string())?;
                        delta::create_with(db, delta::Base::Package(&base), &edited, &job.rel, options)
                    }
                }
                .map_err(|e| e.to_string())?;
                if !w.is_empty() {
                    return Err(w[..w.len().min(3)].join("; "));
                }
                drop(edited);
                let parts = split::split(db, &d).map_err(|e| e.to_string())?;
                drop(d);
                Ok(delta::parallel_map(&parts, |p| mine(seen, project::object_file(&job.rel, &p.ops()[0].path), split::part_bytes(p))))
            })();
            let entry = match made {
                Ok(files) => (job.stamp, files, None),
                Err(why) => {
                    let bytes = match self.editors.get_mut(&job.key) {
                        Some(ed) if ed.is_dirty() => ed.bytes(),
                        _ => std::fs::read(&job.path)?,
                    };
                    let name = job.rel.rsplit('/').next().unwrap_or(&job.rel).to_string();
                    (job.stamp, vec![mine(&self.project.store.seen, project::whole_file(&Target::WholeGame(job.rel)), bytes)], Some(format!("{name}: kept as one file, so one person can edit it at a time ({why})")))
                }
            };
            self.project.cache.insert(job.key, entry);
        }
        self.project.cache.retain(|k, _| order.contains(k));
        for k in &order {
            let (_, files, warning) = &self.project.cache[k];
            out.extend(files.iter().cloned());
            warnings.extend(warning.clone());
        }

        // Sounds: only the replaced ones.
        for edit in self.pck_edits.values() {
            let Some(rel) = crate::twrk::relative(&root, &edit.path) else {
                warnings.push(format!("{}: sounds outside the game folder are not kept", edit.path.display()));
                continue;
            };
            for (id, wem) in &edit.media {
                out.extend([mine(&self.project.store.seen, project::sound_file(&rel, *id), wem.clone())]);
            }
        }
        for s in &project_slots {
            if let Slot::Sounds(_) = s {
                // Written into the game folder: the sounds of the project stay.
                let edited = self.project_path(s).is_ok_and(|p| !self.pck_edits.contains_key(&key(&p.to_string_lossy())) && crate::basestore::read(&p).is_some());
                if edited {
                    keep.extend(self.project.store.seen.keys().filter(|f| slot_of(f).as_ref() == Some(s)).cloned());
                }
            }
        }

        // Tables.
        let rev = self.mcts_rev;
        if self.mcts.is_none() {
            keep.extend(self.project.store.seen.keys().filter(|f| matches!(slot_of(f), Some(Slot::Table(_)))).cloned());
        }
        if let Some(ws) = self.mcts.as_ref() {
            for (id, doc) in &ws.docs {
                let record = crate::basestore::read(&doc.path).filter(|r| r["tables"].is_object());
                if !doc.dirty && !(record.is_some() && project_slots.contains(&Slot::Table(id.clone()))) {
                    self.project.tables.remove(id);
                    continue;
                }
                let stamp = (rev, file_stamp(&doc.path));
                if self.project.tables.get(id).is_none_or(|(s, _)| *s != stamp) {
                    let rel = crate::twrk::relative(&root, &doc.path).unwrap_or_else(|| crate::basestore::game_relative(&doc.path));
                    let d = match &record {
                        Some(r) => mcts::delta::create(&ws.tokens, mcts::delta::Base::Digest(r), &doc.marshal, &rel)?,
                        None => {
                            let base = mcts::parse_obscured(&std::fs::read(&doc.path)?, &ws.tokens)?;
                            mcts::delta::create(&ws.tokens, mcts::delta::Base::Marshal(&base), &doc.marshal, &rel)?
                        }
                    };
                    let files = project::split_rows(id, &d).into_iter().map(|(p, b)| mine(&self.project.store.seen, p, b)).collect();
                    self.project.tables.insert(id.clone(), (stamp, files));
                }
                out.extend(self.project.tables[id].1.iter().cloned());
            }
        }
        Ok((out, keep, warnings))
    }

    /// The edits of a slot are these files' and nothing else.
    fn project_put(&mut self, slot: &Slot, files: &Files) -> Res<Put> {
        let mut put = Put::default();
        match slot {
            Slot::Table(id) => {
                if self.mcts.is_none() {
                    self.mcts_open(&json!({}))?;
                }
                let ws = self.mcts_mut()?;
                if ws.doc(id)?.dirty {
                    ws.discard(&json!({ "doc": id }))?;
                }
                let mut rows = Vec::new();
                for (path, bytes) in files {
                    match project::parse(bytes) {
                        Ok(v) => rows.push((path.clone(), v)),
                        Err(e) => put.problems.push((path.clone(), e)),
                    }
                }
                put.docs.push(id.clone());
                if rows.is_empty() {
                    return Ok(put);
                }
                let tokens = ws.tokens.clone();
                let doc = ws.doc_mut(id)?;
                let mut target = doc.marshal.clone();
                match project::join_rows("", &rows).and_then(|d| mcts::delta::apply(&tokens, &mut target, &d)) {
                    Ok(a) => {
                        doc.marshal = target;
                        doc.mark_changed();
                        put.problems.extend(a.warnings.into_iter().map(|w| (rows[0].0.clone(), w)));
                    }
                    // One bad row does not take the others with it.
                    Err(_) => {
                        for row in &rows {
                            let mut next = doc.marshal.clone();
                            match project::join_rows("", std::slice::from_ref(row)).and_then(|d| mcts::delta::apply(&tokens, &mut next, &d)) {
                                Ok(_) => {
                                    doc.marshal = next;
                                    doc.mark_changed();
                                }
                                Err(e) => put.problems.push((row.0.clone(), e.to_string())),
                            }
                        }
                    }
                }
            }
            Slot::Sounds(_) => {
                let path = self.project_path(slot)?;
                if !path.exists() {
                    return Err(format!("{} is not in this game folder", label(slot)).into());
                }
                let path = path.to_string_lossy().to_string();
                self.pck_call("package.discard", &json!({ "path": path }))?;
                for (file, bytes) in files {
                    let id = file.rsplit('/').next().and_then(|n| n.strip_suffix(".wem")).and_then(|n| n.parse().ok());
                    match id.ok_or_else(|| "its name is not a sound's number".into()).and_then(|id| self.wwise_write(&path, id, bytes.to_vec())) {
                        Ok(_) => {}
                        Err(e) => put.problems.push((file.clone(), e.to_string())),
                    }
                }
                if self.pck_edits.contains_key(&key(&path)) { put.packages.push(path) } else { put.clean.push(path) }
            }
            Slot::Game(_) | Slot::Project(_) | Slot::Outside(_) => {
                let path = self.project_path(slot)?;
                let k = key(&path.to_string_lossy());
                let shown = path.to_string_lossy().to_string();
                self.scripts.remove(&k);
                self.swf_cache = None;
                if files.is_empty() {
                    self.closed.retain(|(c, _, _)| *c != k);
                    self.editors.remove(&k);
                    put.clean.push(shown);
                    return Ok(put);
                }
                let db = self.db()?;
                let rel = match slot {
                    Slot::Game(rel) => Some(rel.as_str()),
                    _ => None,
                };
                if !path.exists() && !self.editors.contains_key(&k) {
                    // Made in the Studio and never saved: recreated in memory.
                    let Some((file, bytes)) = files.iter().find(|(f, _)| !f.ends_with(".tdelta")) else {
                        return Err(format!("{} is not in this game folder", label(slot)).into());
                    };
                    let pkg = Package::parse(bytes).map_err(|e| format!("{file}: {e}"))?;
                    let name = path.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    let mut ed = Editor::from_package(db, name, pkg.clone());
                    ed.replace_package(pkg);
                    ed.textures = self.src.clone();
                    self.editors.insert(k, ed);
                    put.packages.push(shown);
                    return Ok(put);
                }
                let ed = self.editor(&shown)?;
                ed.begin_undo(UNDO);
                if ed.is_dirty() && path.exists() {
                    ed.replace_package(PackageFile::open(&path)?.load()?);
                }
                let r = put_package(db, ed, rel, files, &mut put.problems);
                ed.end_undo();
                if let Err(e) = r {
                    // As it was: nothing of a failed load stays.
                    ed.undo();
                    return Err(e);
                }
                if self.editors[&k].is_dirty() { put.packages.push(shown) } else { put.clean.push(shown) }
            }
        }
        Ok(put)
    }

    /// Load `slots` from the project's files, `kept` files with my version
    /// instead of the disk's. Afterwards nothing that could not be loaded
    /// counts as deleted, and nothing the load itself changed as an edit.
    fn project_load(&mut self, slots: &BTreeSet<Slot>, kept: &BTreeMap<String, Option<Mine>>, before: &Edits) -> Res<Put> {
        let mut put = Put::default();
        let mut by_slot: BTreeMap<&Slot, Vec<String>> = slots.iter().map(|s| (s, Vec::new())).collect();
        for path in self.project.store.seen.keys().chain(kept.keys().filter(|k| !self.project.store.seen.contains_key(*k))) {
            if let Some(v) = slot_of(path).and_then(|s| by_slot.get_mut(&s)) {
                v.push(path.clone());
            }
        }
        for (slot, paths) in by_slot {
            let read = delta::parallel_map(&paths, |p| match kept.get(p) {
                Some(None) => Ok(None),
                Some(Some(m)) => m.content(&self.project.store, p).map(|b| Some(Arc::new(b))).map_err(|e| e.to_string()),
                None => self.project.store.read(p).map(|b| Some(Arc::new(b))).map_err(|e| e.to_string()),
            });
            let mut files: Files = Vec::new();
            for (p, r) in paths.iter().zip(read) {
                match r {
                    Ok(Some(b)) => files.push((p.clone(), b)),
                    Ok(None) => {}
                    Err(e) => {
                        put.problems.push((p.clone(), e));
                        // Mine cannot be put back either: not a deletion.
                        if kept.contains_key(p) {
                            self.project.store.held.insert(p.clone());
                        }
                    }
                }
            }
            match self.project_put(slot, &files) {
                Ok(p) => put.add(p),
                Err(e) => put.problems.push((paths.first().cloned().unwrap_or_default(), format!("{}: {e}", label(slot)))),
            }
        }
        let (now, keep, _) = self.project_edits()?;
        let store = &mut self.project.store;
        let mine = |p: &String| slot_of(p).is_some_and(|s| slots.contains(&s)) && !kept.contains_key(p);
        let seen: Vec<String> = store.seen.keys().filter(|p| mine(p)).cloned().collect();
        // Kept whole by a Studio that could not take it apart, and this one can:
        // the next save does (the same way for everybody).
        let whole = |p: &str| matches!(project::target_of(p), Some(Target::WholeGame(_)));
        let split: BTreeSet<Slot> = seen.iter().filter(|p| whole(p) && !now.contains_key(*p)).filter_map(|p| slot_of(p)).filter(|s| now.keys().any(|n| slot_of(n).as_ref() == Some(s))).collect();
        for p in seen {
            match now.get(&p) {
                None if keep.contains(&p) => {}
                None if whole(&p) && slot_of(&p).is_some_and(|s| split.contains(&s)) => {}
                None => {
                    if !put.problems.iter().any(|(f, _)| *f == p) {
                        // Already in the game's file, or its object is not there.
                        eprintln!("project: {p} changes nothing in this game folder");
                    }
                    store.held.insert(p);
                }
                Some(m) => {
                    store.held.remove(&p);
                    if store.seen.get(&p) != Some(&m.hash) {
                        store.alias.insert(p, m.hash);
                    } else {
                        store.alias.remove(&p);
                    }
                }
            }
        }
        for (p, m) in &now {
            if mine(p) && !store.seen.contains_key(p) && before.get(p).is_none_or(|b| b.hash != m.hash) && !slot_of(p).is_some_and(|s| split.contains(&s)) {
                store.alias.insert(p.clone(), m.hash);
            }
        }
        self.project_trim();
        // Said again by every save until the file is loaded anew.
        self.project.problems.retain(|p, _| slot_of(p).is_none_or(|s| !slots.contains(&s)));
        self.project.problems.extend(put.problems.iter().cloned());
        Ok(put)
    }

    /// Drop the bytes of files that are on disk as they are.
    fn project_trim(&mut self) {
        let p = &mut self.project;
        for m in p.cache.values_mut().flat_map(|c| &mut c.1).chain(p.tables.values_mut().flat_map(|c| &mut c.1)) {
            if p.store.seen.get(&m.0) == Some(&m.1.hash) {
                m.1.packed = None;
            }
        }
    }

    /// SHA-256 of the game's own file at `rel`.
    fn project_original(&mut self, rel: &str) -> Option<String> {
        let path = under(&crate::twrk::game_root(self.dir().ok()?), rel);
        // Edited in place: what is there is not the game's.
        if crate::basestore::read(&path).is_some() {
            return None;
        }
        let stamp = file_stamp(&path);
        stamp?;
        if let Some((_, h)) = self.project.originals.get(rel).filter(|(s, _)| *s == stamp) {
            return Some(h.clone());
        }
        let mut f = std::fs::File::open(&path).ok()?;
        let mut h = Sha256::new();
        std::io::copy(&mut f, &mut h).ok()?;
        let h = project::hex(&h.finalize());
        self.project.originals.insert(rel.to_string(), (stamp, h.clone()));
        Some(h)
    }

    fn slot_original(&self, s: &Slot) -> Option<String> {
        match s {
            Slot::Game(rel) | Slot::Sounds(rel) => Some(rel.clone()),
            Slot::Table(id) => {
                let doc = self.mcts.as_ref()?.doc(id).ok()?;
                Some(crate::basestore::game_relative(&doc.path))
            }
            _ => None,
        }
    }

    fn local_file(dir: &Path) -> PathBuf {
        dir.join(project::LOCAL).join("local.json")
    }

    /// `project.read {dir}`: the details and this computer's state, without opening it.
    pub(super) fn project_read(&mut self, p: &J) -> Res<J> {
        let dir = PathBuf::from(s(p, "dir")?);
        let bytes = std::fs::read(dir.join(project::FILE)).map_err(|e| format!("{}: {e}", project::FILE))?;
        let details = project::parse(&bytes).map_err(|e| format!("{}: {e}", project::FILE))?;
        if details["format"].as_u64().is_none_or(|f| f > project::FORMAT) {
            return Err("this project was saved by a newer Studio: update to open it".into());
        }
        let local = std::fs::read(Self::local_file(&dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(J::Null);
        Ok(json!({ "details": details, "local": local }))
    }

    /// `project.open {dir}`: put a project's edits into the open game folder.
    pub(super) fn project_open(&mut self, p: &J) -> Res<J> {
        let dir = PathBuf::from(s(p, "dir")?);
        let read = self.project_read(p)?;
        self.project = Project { store: Store::new(&dir), ..Default::default() };
        if let Some(o) = read["local"]["outside"].as_object() {
            self.project.outside = o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str().filter(|p| !project::is_network(p))?.to_string()))).collect();
        }
        // Edits made before opening: they are the project's from now on.
        let (before, ..) = self.project_edits()?;
        let disk = self.project.store.scan()?;
        for path in disk.keys() {
            let bytes = self.project.store.read(path)?;
            self.project.store.note(path, Some(&bytes));
        }
        let slots: BTreeSet<Slot> = disk.keys().filter_map(|p| slot_of(p)).collect();
        // An edit of the same file made before stays, over the project's.
        let kept: BTreeMap<String, Option<Mine>> = before.iter().filter(|(p, _)| slot_of(p).is_some_and(|s| slots.contains(&s))).map(|(p, m)| (p.clone(), Some(m.clone()))).collect();
        let put = self.project_load(&slots, &kept, &before)?;
        let mut different = Vec::new();
        if let Some(o) = read["details"]["originals"].as_object() {
            for (rel, h) in o.clone() {
                if !project::is_inside(&rel) {
                    continue;
                }
                if self.project_original(&rel).is_some_and(|mine| h.as_str() != Some(&mine)) {
                    different.push(rel);
                }
            }
        }
        let mut r = self.project_report(put, &slots);
        r["details"] = read["details"].clone();
        r["local"] = read["local"].clone();
        r["gameDiffers"] = json!(different);
        Ok(r)
    }

    fn project_report(&self, put: Put, slots: &BTreeSet<Slot>) -> J {
        let names: BTreeSet<String> = self.project.store.seen.keys().filter_map(|p| slot_of(p)).map(|s| match &s {
            Slot::Table(_) => self.slot_original(&s).and_then(|r| r.rsplit('/').next().map(str::to_string)).unwrap_or_else(|| label(&s)),
            _ => label(&s),
        }).map(|n| n.to_ascii_lowercase()).collect();
        json!({
            "packages": put.packages, "docs": put.docs, "clean": put.clean, "loaded": slots.len(), "files": names,
            "problems": self.project.problems.iter().map(|(path, why)| json!({ "path": path, "why": why, "damaged": damage(&self.project.store, path).is_some() })).collect::<Vec<_>>(),
        })
    }

    /// `project.status {}`: whether the folder changed since it was last read or written.
    pub(super) fn project_status(&mut self) -> Res<J> {
        if self.project.store.dir.as_os_str().is_empty() {
            return Err("no project is open".into());
        }
        let disk = self.project.store.scan()?;
        let seen = &self.project.store.seen;
        let changed: Vec<&String> = disk.iter().filter(|(p, h)| seen.get(*p) != Some(h)).map(|(p, _)| p).chain(seen.keys().filter(|p| !disk.contains_key(*p))).collect();
        Ok(json!({ "changed": changed }))
    }

    pub(super) fn project_close(&mut self) -> Res<J> {
        self.project = Project::default();
        Ok(J::Bool(true))
    }

    /// `project.save {dir, details, local, take?}`: write what changed here,
    /// load what changed there. `take` answers conflicts by file: `"mine"`,
    /// `"theirs"`, or sides by place in it.
    pub(super) fn project_save(&mut self, p: &J) -> Res<J> {
        let r = self.project_save_now(p);
        if r.is_err() {
            // Made again next time, with their bytes.
            self.project.cache.clear();
            self.project.tables.clear();
        }
        r
    }

    fn project_save_now(&mut self, p: &J) -> Res<J> {
        let dir = PathBuf::from(s(p, "dir")?);
        let take = p.get("take").cloned().unwrap_or(J::Null);
        if self.project.store.dir != dir {
            self.project = Project { store: Store::new(&dir), ..Default::default() };
        }
        std::fs::create_dir_all(&dir)?;
        let db = self.db()?;
        let root = crate::twrk::game_root(self.dir()?);
        let (mine, keep, warnings) = self.project_edits()?;
        let disk = self.project.store.scan()?;
        let mut paths: BTreeSet<String> = mine.keys().cloned().collect();
        paths.extend(disk.keys().cloned());
        paths.extend(self.project.store.seen.keys().cloned());
        paths.remove(project::FILE);

        // The file to write as it is, or none.
        let mut writes: Vec<(String, Option<Mine>)> = Vec::new();
        let mut theirs: Vec<String> = Vec::new();
        let mut load: BTreeSet<Slot> = BTreeSet::new();
        let mut conflicts: Vec<J> = Vec::new();
        let mut asked: Vec<(J, Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>)> = Vec::new();
        let mut open: BTreeMap<String, Option<Mine>> = BTreeMap::new();
        let mut damaged: Vec<(String, String)> = Vec::new();
        for path in &paths {
            let store = &self.project.store;
            let (m, d) = (mine.get(path), disk.get(path));
            let here = !keep.contains(path) && store.mine_changed(path, m.map(|m| &m.hash));
            let there = store.seen.get(path) != d;
            let Some(slot) = slot_of(path) else { continue };
            match (here, there) {
                (false, false) => {}
                (true, false) => {
                    let same = match (m, d) {
                        (Some(m), Some(_)) if path.ends_with(".tdelta") => same_object(db, &m.content(store, path)?, &store.read(path)?),
                        (Some(m), Some(_)) if path.ends_with(".json") => same_row(&m.content(store, path)?, &store.read(path)?),
                        _ => false,
                    };
                    if same {
                        self.project.store.alias.insert(path.clone(), m.unwrap().hash);
                    } else {
                        writes.push((path.clone(), m.cloned()));
                    }
                }
                // What is open stays until the file is good again.
                (false, true) if m.is_some() && d.is_some() && store.seen.contains_key(path) && damage(store, path).is_some() => {
                    damaged.extend(damage(store, path).map(|why| (path.clone(), why)));
                    open.insert(path.clone(), m.cloned());
                }
                (false, true) => {
                    theirs.push(path.clone());
                    load.insert(slot);
                }
                (true, true) if m.map(|m| &m.hash) == d => theirs.push(path.clone()),
                (true, true) => {
                    let b = m.map(|m| m.content(store, path)).transpose()?;
                    let on_disk = d.map(|_| store.read(path)).transpose()?;
                    let base = store.seen_bytes.get(path).cloned();
                    // A base that is known to exist but not held cannot tell what was put back.
                    let blind = base.is_none() && store.seen.contains_key(path);
                    let original = || if blind { None } else { PackageFile::open(match &slot { Slot::Game(rel) => under(&root, rel), _ => return None }).and_then(|f| f.load()).ok() };
                    let merged = merge_edit(db, original, path, base.as_deref(), b.as_deref(), on_disk.as_deref(), &take[path]);
                    match merged {
                        Merged::Done(r) => {
                            if r == on_disk {
                                theirs.push(path.clone());
                            } else {
                                writes.push((path.clone(), r.clone().map(|r| Mine::new(&BTreeMap::new(), path, r))));
                            }
                            if r != b {
                                load.insert(slot);
                            }
                        }
                        Merged::Ask(clashes) => {
                            let mut c = describe(path, b.as_deref(), on_disk.as_deref());
                            c["clashes"] = clashes.iter().map(|c| c.json()).collect();
                            asked.push((c, base.clone(), b.clone(), on_disk.clone()));
                            open.insert(path.clone(), m.cloned());
                        }
                    }
                }
            }
        }

        for (mut c, base, mine, theirs) in asked {
            self.project_sides(&mut c, base.as_deref(), mine.as_deref(), theirs.as_deref());
            conflicts.push(c);
        }

        // A package this Studio keeps whole replaces its objects' files (they
        // are in it): they would be applied over it.
        let mut parts: Vec<String> = Vec::new();
        for (path, m) in &writes {
            if let (Some(Target::WholeGame(rel)), Some(_)) = (project::target_of(path), m) {
                let of = Target::Package(rel);
                parts.extend(self.project.store.held.iter().filter(|p| project::target_of(p).as_ref() == Some(&of)).cloned());
            }
        }
        writes.extend(parts.into_iter().map(|p| (p, None)));

        // The version not taken is kept, so an answer can be changed.
        if take.is_object() {
            for path in take.as_object().unwrap().keys() {
                let old = self.project.store.dir.join(project::LOCAL).join("replaced");
                for (side, bytes) in [("mine", mine.get(path).and_then(|m| m.packed.as_deref().cloned())), ("theirs", disk.get(path).and_then(|_| std::fs::read(self.project.store.path(path)).ok()))] {
                    if let (Some(b), Some(_)) = (bytes, slot_of(path)) {
                        project::write_file(&under(&old, &format!("{side}/{path}")), &b)?;
                    }
                }
            }
        }

        let (mut written, mut removed) = (0, 0);
        let mut touched: BTreeSet<Slot> = BTreeSet::new();
        let mut warnings = warnings;
        for (path, file) in &writes {
            touched.extend(slot_of(path));
            match file {
                Some(m) => {
                    // Without its bytes it is what the project already had.
                    let packed = match &m.packed {
                        Some(b) => b.clone(),
                        None => Arc::new(project::pack(path, m.content(&self.project.store, path)?)),
                    };
                    if packed.len() > project::TOO_BIG {
                        warnings.push(format!("{path} is {} MB: GitHub refuses files over 100 MB (other git servers may not)", packed.len() / 1_000_000));
                    }
                    self.project.store.write_packed(path, &packed, m.hash)?;
                    written += 1;
                }
                None => {
                    self.project.store.remove(path)?;
                    removed += 1;
                }
            }
        }
        for path in &theirs {
            let bytes = if disk.contains_key(path) { Some(self.project.store.read(path)?) } else { None };
            self.project.store.note(path, bytes.as_deref());
        }
        let put = if load.is_empty() { Put::default() } else { self.project_load(&load, &open, &mine)? };
        self.project_trim();

        // The details: merged field by field like a row.
        let store = &self.project.store;
        let base = store.seen_bytes.get(project::FILE).cloned();
        let on_disk = disk.get(project::FILE).map(|_| store.read(project::FILE)).transpose()?;
        let known = base.as_deref().and_then(|b| project::parse(b).ok()).unwrap_or(J::Null);
        let mut originals: BTreeMap<String, J> = known["originals"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())).collect();
        let slots: BTreeSet<Slot> = store.seen.keys().filter_map(|p| slot_of(p)).collect();
        let here: BTreeMap<String, Slot> = slots.iter().filter_map(|s| Some((self.slot_original(s)?, s.clone()))).collect();
        originals.retain(|rel, _| here.contains_key(rel) || self.mcts.is_none());
        for (rel, slot) in &here {
            if touched.contains(slot) || !originals.contains_key(rel) {
                if let Some(h) = self.project_original(rel) {
                    originals.insert(rel.clone(), json!(h));
                }
            }
        }
        let mut details = p.get("details").cloned().filter(J::is_object).unwrap_or_else(|| json!({}));
        // Fields of the file this Studio does not show stay.
        for (k, v) in known.as_object().into_iter().flatten() {
            if details.get(k).is_none() {
                details[k] = v.clone();
            }
        }
        details["originals"] = J::Object(originals.into_iter().collect());
        let mut whole = Map::new();
        whole.insert("format".into(), json!(project::FORMAT));
        whole.extend(details.as_object().cloned().unwrap_or_default());
        whole.insert("format".into(), json!(project::FORMAT));
        let mut text = project::text(&J::Object(whole));
        if let Some(b) = base.as_deref().filter(|b| project::parse(b).ok() == project::parse(&text).ok()) {
            text = b.to_vec();
        }
        let mut new_details = J::Null;
        let mut details_problem = J::Null;
        if on_disk.as_deref().is_some_and(|d| project::parse(d).is_err()) {
            details_problem = json!({ "damaged": true, "path": project::FILE, "why": project::parse(on_disk.as_deref().unwrap()).unwrap_err() });
        } else {
            match project::merge_text(base.as_deref(), Some(&text), on_disk.as_deref(), &take[project::FILE]) {
                Merged::Done(Some(b)) => {
                    if on_disk.as_ref() != Some(&b) {
                        self.project.store.write(project::FILE, &b)?;
                        written += 1;
                    } else {
                        self.project.store.note(project::FILE, Some(&b));
                    }
                    if b != text {
                        new_details = project::parse(&b)?;
                    }
                }
                Merged::Done(None) => self.project.store.write(project::FILE, &text)?,
                Merged::Ask(clashes) => {
                    let mut c = describe(project::FILE, Some(&text), on_disk.as_deref());
                    c["clashes"] = clashes.iter().map(|c| c.json()).collect();
                    conflicts.push(c);
                }
            }
        }

        project::write_git_files(&dir)?;
        let mut local = p.get("local").cloned().filter(J::is_object).unwrap_or_else(|| json!({}));
        local["outside"] = json!(self.project.outside);
        let local = project::text(&local);
        if std::fs::read(Self::local_file(&dir)).ok().as_ref() != Some(&local) {
            project::write_file(&Self::local_file(&dir), &local)?;
        }
        let mut r = self.project_report(put, &load);
        let more = damaged.into_iter().map(|(path, why)| json!({ "path": path, "why": why, "damaged": true })).chain(Some(details_problem).filter(J::is_object));
        r["problems"].as_array_mut().unwrap().extend(more);
        r["written"] = json!(written);
        r["removed"] = json!(removed);
        r["conflicts"] = json!(conflicts);
        r["warnings"] = json!(warnings);
        r["details"] = new_details;
        Ok(r)
    }

    /// `project.check {}`: whether the files on disk give what is open, by
    /// building every edited file again from them.
    pub(super) fn project_check(&mut self) -> Res<J> {
        let db = self.db()?;
        let (mine, ..) = self.project_edits()?;
        let disk = self.project.store.scan()?;
        let mut slots: BTreeMap<Slot, Files> = mine.keys().filter_map(|p| Some((slot_of(p)?, Vec::new()))).collect();
        for path in disk.keys() {
            if let Some(slot) = slot_of(path) {
                slots.entry(slot).or_default().push((path.clone(), Arc::new(self.project.store.read(path)?)));
            }
        }
        let mut diffs: Vec<String> = Vec::new();
        for (slot, files) in &slots {
            let name = label(slot);
            let path = self.project_path(slot)?;
            let mut problems = Vec::new();
            match slot {
                Slot::Table(id) => {
                    let ws = self.mcts()?;
                    let mut fresh = mcts::parse_obscured(&std::fs::read(&path)?, &ws.tokens)?;
                    let rows = files.iter().map(|(p, b)| Ok((p.clone(), project::parse(b)?))).collect::<Result<Vec<_>, String>>()?;
                    mcts::delta::apply(&ws.tokens, &mut fresh, &project::join_rows("", &rows)?)?;
                    diffs.extend(mcts::delta::compare(&ws.tokens, &ws.doc(id)?.marshal, &fresh).into_iter().map(|d| format!("{name}: {d}")));
                }
                Slot::Sounds(_) => {
                    for (p, b) in files {
                        if mine.get(p).is_none_or(|m| m.hash != hash(b)) {
                            diffs.push(format!("{name}: {p}"));
                        }
                    }
                }
                _ => {
                    let rel = match slot {
                        Slot::Game(r) => Some(r.as_str()),
                        _ => None,
                    };
                    let mut fresh = match path.exists() {
                        true => Editor::open(db, &path)?,
                        false => Editor::from_package(db, name.clone(), Package::parse(files.first().map(|f| f.1.as_slice()).unwrap_or(&[]))?),
                    };
                    put_package(db, &mut fresh, rel, files, &mut problems)?;
                    let fresh = Package::parse(&fresh.bytes_uncompressed())?;
                    let open = Package::parse(&self.editor(&path.to_string_lossy())?.bytes_uncompressed())?;
                    diffs.extend(delta::compare(db, &open, &fresh).into_iter().map(|d| format!("{name}: {d}")));
                }
            }
            diffs.extend(problems.into_iter().map(|(p, w)| format!("{p}: {w}")));
        }
        for p in mine.keys().filter(|p| !disk.contains_key(*p)) {
            diffs.push(format!("{p}: not written"));
        }
        Ok(json!({ "files": disk.len(), "differences": diffs }))
    }

    /// `project.convert {dir, details, local, from}`: write what is open as a
    /// project folder, for a project that was one file (`from`). Only when the
    /// folder gives the same edits again is `from` renamed to `<from>.bak`;
    /// otherwise what was written goes and the project is as it was.
    pub(super) fn project_convert(&mut self, p: &J) -> Res<J> {
        let dir = PathBuf::from(s(p, "dir")?);
        let from = PathBuf::from(s(p, "from")?);
        let made: Vec<PathBuf> = [project::FILE, project::EDITS, ".gitignore", ".gitattributes"].iter().map(|n| dir.join(n)).filter(|f| !f.exists()).collect();
        for n in [project::FILE, project::EDITS] {
            if dir.join(n).exists() {
                return Err(format!("{} already exists in {}: this folder is a project already", n, dir.display()).into());
            }
        }
        self.project = Project::default();
        let outcome = self.project_save(p).and_then(|saved| Ok((saved, self.project_check()?)));
        let failed = match &outcome {
            Ok((saved, check)) => {
                let bad = check["differences"].as_array().is_none_or(|d| !d.is_empty()) || saved["conflicts"].as_array().is_some_and(|c| !c.is_empty());
                bad.then(|| check["differences"].as_array().into_iter().flatten().filter_map(|d| d.as_str()).take(3).collect::<Vec<_>>().join("; "))
            }
            Err(e) => Some(e.to_string()),
        };
        if let Some(why) = failed {
            for f in made {
                let _ = if f.is_dir() { std::fs::remove_dir_all(&f) } else { std::fs::remove_file(&f) };
            }
            self.project = Project::default();
            return Err(format!("the folder did not give the same edits again, so the project stays as it was ({why})").into());
        }
        let bak = (1..).map(|n| PathBuf::from(format!("{}.bak{}", from.display(), if n == 1 { String::new() } else { n.to_string() }))).find(|b| !b.exists()).unwrap();
        std::fs::rename(&from, &bak)?;
        let (mut saved, check) = outcome?;
        saved["backup"] = json!(bak.to_string_lossy());
        saved["count"] = check["files"].clone();
        Ok(saved)
    }

    /// `project.merge {files: [{path, base, mine, theirs, out}], take}`: git's
    /// three versions of files both sides changed (paths of copies, `null`:
    /// no file). A merged one is written to `out` (not when it is deleted).
    pub(super) fn project_merge(&mut self, p: &J) -> Res<J> {
        let root = self.dir().map(crate::twrk::game_root).ok();
        let none = ClassDb::new();
        let db: &ClassDb = match self.db() {
            Ok(db) => db,
            Err(_) => &none,
        };
        let mut out: Vec<J> = Vec::new();
        let mut asked = Vec::new();
        for f in p["files"].as_array().into_iter().flatten() {
            let path = s(f, "path")?;
            let read = |k: &str| -> Res<Option<Vec<u8>>> { Ok(f[k].as_str().map(std::fs::read).transpose()?.map(|b| project::unpack(path, b)).transpose()?) };
            let (base, mine, theirs) = (read("base")?, read("mine")?, read("theirs")?);
            let original = || match (slot_of(path), &root) {
                (Some(Slot::Game(rel)), Some(root)) if project::is_inside(&rel) => PackageFile::open(under(root, &rel)).and_then(|f| f.load()).ok(),
                _ => None,
            };
            let mut r = describe(path, mine.as_deref(), theirs.as_deref());
            match merge_edit(db, original, path, base.as_deref(), mine.as_deref(), theirs.as_deref(), &p["take"][path]) {
                Merged::Done(b) => {
                    r["done"] = json!(true);
                    r["deleted"] = json!(b.is_none());
                    if let Some(b) = b {
                        std::fs::write(s(f, "out")?, project::pack(path, b))?;
                    }
                }
                Merged::Ask(clashes) => {
                    r["done"] = json!(false);
                    r["clashes"] = clashes.iter().map(|c| c.json()).collect();
                    asked.push((out.len(), base, mine, theirs));
                }
            }
            out.push(r);
        }
        for (n, base, mine, theirs) in asked {
            self.project_sides(&mut out[n], base.as_deref(), mine.as_deref(), theirs.as_deref());
        }
        Ok(json!({ "files": out }))
    }
}
