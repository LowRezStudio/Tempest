//! Package editing: rename, delete and copy objects, read and write
//! properties by path, and save the result the way the cooker stored it.
//!
//! Objects are parsed on demand and written back only when touched. A
//! deleted export becomes the same zero-size, class-less placeholder the
//! cooker leaves behind (no index shifting), and every reference to it is
//! cleared. Copying brings an object's whole dependency closure over from
//! the source package (sub-objects, materials, textures…), reusing objects
//! the destination already has at the same path, and turns references to
//! classes and other script objects into imports.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use tempest_unrealscript::context::ObjRef;
use tempest_unrealscript::objects::{Layout, NameTable, PropertyKind};
use tempest_upk::flags::compression;
use tempest_upk::io::{Error, FName, PackageIndex, Result};
use tempest_upk::{ObjectExport, Package, PackageFile, WriteOptions};

use crate::dump::Dumper;
use crate::object::{none_name, package_layout, parse_export, write_parsed, Object, Parsed};
use crate::reflect::ClassDb;
use crate::value::{kind_from_type_name, tag_type_name, Member, Property, StructValue, Value};
use crate::visit::{references, Visit, Visitor};

pub struct Editor<'a> {
    pub db: &'a ClassDb,
    pub name: String,
    pub pkg: Package,
    layout: Layout,
    objects: HashMap<usize, Parsed>,
    dirty: HashSet<usize>,
    was_compressed: bool,
    pub(crate) obscured: bool,
    /// The whole package was regenerated (script recompile) and not saved yet.
    rebuilt: bool,
    /// Undo journal: one entry per operation (`begin_undo`), newest last.
    undo: Vec<UndoEntry>,
    /// What `undo` reverted, newest last: the entries putting it back. Any
    /// new operation drops them.
    redo: Vec<UndoEntry>,
    /// The entry capturing the operation in progress.
    current: Option<UndoEntry>,
    /// The texture caches of the game folder: copies of textures whose
    /// engine path changes get their cached mips inline (see `copy_into`).
    pub textures: Option<std::sync::Arc<crate::texcache::TextureSource>>,
}

const MAX_UNDO: usize = 50;

/// State of one export before an operation touched it.
struct Snapshot {
    index: usize,
    export: ObjectExport,
    data: Vec<u8>,
    parsed: Option<Parsed>,
    dirty: bool,
}

/// Everything needed to put the package back as it was before one operation.
pub struct UndoEntry {
    pub label: String,
    snapshots: Vec<Snapshot>,
    /// (exports, imports, names) counts before: anything appended is cut off.
    lens: (usize, usize, usize),
    /// Whole-package snapshot (script recompiles replace everything).
    full: Option<Box<FullSnapshot>>,
    /// The summary before (texture allocations change with texture imports).
    summary: tempest_upk::package::Summary,
    /// The operation's result has been written to disk: undoing it makes the
    /// package dirty again instead of restoring the pre-operation dirty flags.
    saved: bool,
    /// Table entries cut off by an undo, appended again by its redo.
    tail: Option<Box<Tail>>,
}

/// The exports, imports and names past an entry's `lens`, with the exports'
/// parsed objects and dirty flags.
#[derive(Default)]
struct Tail {
    exports: Vec<ObjectExport>,
    data: Vec<Vec<u8>>,
    depends: Vec<Vec<i32>>,
    objects: Vec<Option<Parsed>>,
    dirty: Vec<bool>,
    imports: Vec<tempest_upk::package::ObjectImport>,
    names: Vec<tempest_upk::package::NameEntry>,
}

/// The items of `v` from `at` on (none when it is shorter).
fn cut<T>(v: &mut Vec<T>, at: usize) -> Vec<T> {
    if v.len() > at {
        v.split_off(at)
    } else {
        Vec::new()
    }
}

/// (package, parsed objects, dirty set, rebuilt flag) before a whole-package replacement.
type FullSnapshot = (Package, HashMap<usize, Parsed>, HashSet<usize>, bool);

impl UndoEntry {
    /// Nothing was snapshotted and no table grew: not worth an entry.
    fn is_empty(&self, pkg: &Package) -> bool {
        self.snapshots.is_empty() && self.full.is_none() && self.lens == (pkg.exports.len(), pkg.imports.len(), pkg.names.len()) && self.summary == pkg.summary
    }
}

/// What [`Editor::copy_with`] does with references to other exports of the
/// source package (sub-objects of the copied object are always copied).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyMode {
    /// Copy every referenced export too.
    Deep,
    /// Clear references to objects the destination lacks.
    Clear,
    /// Reference them in the source package (imports): a copy that keeps
    /// using the original's materials, textures, skeleton…
    Import,
    /// An actor placed into a level: content it uses (meshes, materials,
    /// textures, brush models) is copied like `Deep`, references to other
    /// level objects (actors, levels, Kismet, reach specs) are cleared, and
    /// its sub-objects are always copied, even where the destination has
    /// objects at the same paths.
    Placed,
}

/// Classes whose objects belong to a level rather than to its content: a
/// placed copy never brings them along.
const LEVEL_CLASSES: [&str; 5] = ["Actor", "Level", "World", "SequenceObject", "ReachSpec"];

impl<'a> Editor<'a> {
    pub fn open(db: &'a ClassDb, path: impl AsRef<Path>) -> Result<Editor<'a>> {
        let path = path.as_ref();
        let pf = PackageFile::open(path)?;
        let pkg = pf.load()?;
        let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        Ok(Editor::from_package(db, name, pkg))
    }

    pub fn from_package(db: &'a ClassDb, name: String, pkg: Package) -> Editor<'a> {
        let layout = package_layout(&pkg);
        let obscured = pkg.summary.compression_flags & compression::OBSCURED != 0;
        Editor { db, name, was_compressed: pkg.was_compressed, obscured, pkg, layout, objects: HashMap::new(), dirty: HashSet::new(), rebuilt: false, undo: Vec::new(), redo: Vec::new(), current: None, textures: None }
    }

    // ----- undo -------------------------------------------------------------

    /// Start recording an operation; the previous one is filed (if it
    /// changed anything). Every mutation below snapshots what it touches.
    pub fn begin_undo(&mut self, label: impl Into<String>) {
        self.end_undo();
        self.current = Some(UndoEntry { label: label.into(), snapshots: Vec::new(), lens: (self.pkg.exports.len(), self.pkg.imports.len(), self.pkg.names.len()), full: None, summary: self.pkg.summary.clone(), saved: false, tail: None });
    }

    pub fn end_undo(&mut self) {
        if let Some(e) = self.current.take() {
            if !e.is_empty(&self.pkg) {
                self.redo.clear();
                self.undo.push(e);
                if self.undo.len() > MAX_UNDO {
                    self.undo.remove(0);
                }
            }
        }
    }

    /// Record export `i` before it changes (once per operation).
    fn snapshot(&mut self, i: usize) {
        const SNAPSHOT_PARSED_MAX: usize = 1 << 20;
        let Some(cur) = &mut self.current else { return };
        if cur.full.is_some() || cur.snapshots.iter().any(|s| s.index == i) || i >= self.pkg.exports.len() {
            return;
        }
        // Exports appended by this operation are undone by truncation.
        if i >= cur.lens.0 {
            return;
        }
        let data = self.pkg.export_data.get(i).cloned().unwrap_or_default();
        let dirty = self.dirty.contains(&i);
        // A clean export's payload is its exact state, and undo reparses an
        // export whose snapshot has no parsed form; a large one (a movie's
        // millions of byte values) is not worth a second parsed copy.
        let parsed = if dirty || data.len() < SNAPSHOT_PARSED_MAX { self.objects.get(&i).cloned() } else { None };
        cur.snapshots.push(Snapshot { index: i, export: self.pkg.exports[i].clone(), data, parsed, dirty });
    }

    /// Labels of what `undo` would revert, newest first.
    pub fn undo_labels(&self) -> Vec<String> {
        let mut v: Vec<String> = self.undo.iter().map(|e| e.label.clone()).collect();
        if let Some(c) = &self.current {
            if !c.is_empty(&self.pkg) {
                v.push(c.label.clone());
            }
        }
        v.reverse();
        v
    }

    /// Revert the last operation. Returns its label.
    pub fn undo(&mut self) -> Option<String> {
        self.end_undo();
        let e = self.undo.pop()?;
        let label = e.label.clone();
        let back = self.apply(e);
        self.redo.push(back);
        Some(label)
    }

    /// Put back the last operation `undo` reverted. Returns its label.
    pub fn redo(&mut self) -> Option<String> {
        // An operation in progress is filed first, which drops what could be redone.
        self.end_undo();
        let e = self.redo.pop()?;
        let label = e.label.clone();
        let back = self.apply(e);
        self.undo.push(back);
        Some(label)
    }

    /// Labels of what `redo` would put back, newest first.
    pub fn redo_labels(&self) -> Vec<String> {
        self.redo.iter().rev().map(|e| e.label.clone()).collect()
    }

    /// Put the package back as `e` recorded it. Returns the entry that puts
    /// the current state back (what undo hands to redo, and redo to undo).
    fn apply(&mut self, e: UndoEntry) -> UndoEntry {
        let lens = (self.pkg.exports.len(), self.pkg.imports.len(), self.pkg.names.len());
        let mut back = UndoEntry { label: e.label, snapshots: Vec::new(), lens, full: None, summary: self.pkg.summary.clone(), saved: false, tail: None };
        if let Some(full) = e.full {
            let (pkg, objects, dirty, rebuilt) = *full;
            self.layout = package_layout(&pkg);
            let now = (std::mem::replace(&mut self.pkg, pkg), std::mem::replace(&mut self.objects, objects), std::mem::replace(&mut self.dirty, dirty), self.rebuilt);
            back.full = Some(Box::new(now));
            // The whole package differs from the saved file again.
            self.rebuilt = rebuilt || e.saved;
            return back;
        }
        let saved = e.saved;
        let tables_changed = e.lens != lens || e.summary != self.pkg.summary;
        for snap in e.snapshots.into_iter().rev() {
            let i = snap.index;
            if i < self.pkg.exports.len() {
                back.snapshots.push(Snapshot { index: i, export: self.pkg.exports[i].clone(), data: self.pkg.export_data.get(i).cloned().unwrap_or_default(), parsed: self.objects.get(&i).cloned(), dirty: self.dirty.contains(&i) });
                self.pkg.exports[i] = snap.export;
                while self.pkg.export_data.len() <= i {
                    self.pkg.export_data.push(Vec::new());
                }
                self.pkg.export_data[i] = snap.data;
            }
            match snap.parsed {
                Some(p) => {
                    self.objects.insert(i, p);
                }
                None => {
                    self.objects.remove(&i);
                }
            }
            if snap.dirty || saved {
                self.dirty.insert(i);
            } else {
                self.dirty.remove(&i);
            }
        }
        if saved && tables_changed {
            self.rebuilt = true;
        }
        let (ne, ni, nn) = e.lens;
        let mut tail = Tail::default();
        for j in ne..self.pkg.exports.len() {
            tail.objects.push(self.objects.remove(&j));
            tail.dirty.push(self.dirty.remove(&j));
        }
        tail.exports = cut(&mut self.pkg.exports, ne);
        tail.data = cut(&mut self.pkg.export_data, ne);
        tail.depends = cut(&mut self.pkg.depends, ne);
        tail.imports = cut(&mut self.pkg.imports, ni);
        tail.names = cut(&mut self.pkg.names, nn);
        if !tail.names.is_empty() {
            self.pkg.rebuild_name_lookup();
        }
        if let Some(t) = e.tail {
            let base = self.pkg.exports.len();
            for (k, (parsed, dirty)) in t.objects.into_iter().zip(t.dirty).enumerate() {
                if let Some(p) = parsed {
                    self.objects.insert(base + k, p);
                }
                if dirty || saved {
                    self.dirty.insert(base + k);
                }
            }
            self.pkg.exports.extend(t.exports);
            self.pkg.export_data.extend(t.data);
            self.pkg.depends.extend(t.depends);
            self.pkg.imports.extend(t.imports);
            if !t.names.is_empty() {
                self.pkg.names.extend(t.names);
                self.pkg.rebuild_name_lookup();
            }
        }
        if !(tail.exports.is_empty() && tail.imports.is_empty() && tail.names.is_empty()) {
            back.tail = Some(Box::new(tail));
        }
        self.pkg.summary = e.summary;
        back
    }

    /// Store a rewritten object for export `i` (recorded for undo, marked dirty).
    pub fn replace_object(&mut self, i: usize, obj: Object) -> Result<()> {
        if i >= self.pkg.exports.len() {
            return Err(Error::Format(format!("no export {i}")));
        }
        self.snapshot(i);
        self.objects.insert(i, Parsed::Object(obj));
        self.dirty.insert(i);
        Ok(())
    }

    /// Swap in a regenerated package (a recompiled script package): parsed
    /// objects are dropped, the storage flags of the original are kept so
    /// `save` writes it the same way.
    pub fn replace_package(&mut self, mut pkg: Package) {
        // Shown as "compressed" when it will be saved that way: the editor's
        // storage flags come from the file, not from the compiler's output.
        pkg.was_compressed = self.was_compressed;
        if self.obscured {
            pkg.summary.compression_flags |= compression::OBSCURED;
        } else {
            pkg.summary.compression_flags &= !compression::OBSCURED;
        }
        if let Some(cur) = &mut self.current {
            if cur.full.is_none() {
                cur.snapshots.clear();
                cur.full = Some(Box::new((self.pkg.clone(), self.objects.clone(), self.dirty.clone(), self.rebuilt)));
            }
        }
        self.layout = package_layout(&pkg);
        self.pkg = pkg;
        // A compiled package gets its serial sizes on save; the tables are
        // shown (and classes recognised) before that, so fill them in now.
        for i in 0..self.pkg.exports.len() {
            if let Some(d) = self.pkg.export_data.get(i) {
                self.pkg.exports[i].serial_size = d.len() as i32;
            }
        }
        self.objects.clear();
        self.dirty.clear();
        self.rebuilt = true;
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The package being edited (read-only: mutate it through the methods above).
    pub fn package(&self) -> &Package {
        &self.pkg
    }

    /// The class database used to parse and inspect exports.
    pub fn db(&self) -> &ClassDb {
        self.db
    }

    /// The parsed form of export `i` (cached).
    pub fn parsed(&mut self, i: usize) -> Result<&mut Parsed> {
        if i >= self.pkg.exports.len() {
            return Err(Error::Format(format!("no export {i}")));
        }
        if !self.objects.contains_key(&i) {
            let p = parse_export(self.db, &self.pkg, self.layout, i, &self.pkg.export_data[i]);
            self.objects.insert(i, p);
        }
        Ok(self.objects.get_mut(&i).unwrap())
    }

    /// Read export `i` as an object next to the package, without copying it
    /// (a movie's `RawData` alone is millions of values).
    pub fn with_object<T>(&mut self, i: usize, f: impl FnOnce(&Package, &Object) -> T) -> Result<T> {
        self.object(i)?;
        let Some(Parsed::Object(o)) = self.objects.get(&i) else { unreachable!("object() parsed it") };
        Ok(f(&self.pkg, o))
    }

    /// Export `i` as an editable object (error for script objects and raw payloads).
    pub fn object(&mut self, i: usize) -> Result<&mut Object> {
        let full = self.pkg.full_name(PackageIndex::export(i));
        match self.parsed(i)? {
            Parsed::Object(o) => Ok(o),
            Parsed::Script(_) => Err(Error::Format(format!("{full} is a script object; use uscript to edit it"))),
            Parsed::Empty => Err(Error::Format(format!("{full} is an empty placeholder"))),
            Parsed::Raw { error, .. } => Err(Error::Format(format!("{full} could not be parsed: {error}"))),
        }
    }

    pub fn mark_dirty(&mut self, i: usize) {
        self.dirty.insert(i);
    }

    /// Replace the raw serialized payload of export `i` (the inverse of
    /// extracting it): no parsing, written as given.
    pub fn set_raw(&mut self, i: usize, data: Vec<u8>) -> Result<()> {
        if i >= self.pkg.exports.len() {
            return Err(Error::Format(format!("no export {i}")));
        }
        self.snapshot(i);
        self.pkg.set_export_data(i, data);
        self.objects.remove(&i);
        self.dirty.insert(i);
        Ok(())
    }

    pub fn is_dirty(&self) -> bool {
        self.rebuilt || !self.dirty.is_empty()
    }

    /// Export `i` was changed (or added) since the package was opened or saved.
    pub fn is_export_dirty(&self, i: usize) -> bool {
        self.dirty.contains(&i)
    }

    /// Unsaved edits to individual objects (as opposed to a whole-package rebuild).
    pub fn has_object_edits(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// Resolve `<idx|path>` to an export index.
    pub fn find(&self, what: &str) -> Result<usize> {
        if let Ok(i) = what.parse::<usize>() {
            if i < self.pkg.exports.len() {
                return Ok(i);
            }
            return Err(Error::Format(format!("export {i} out of range (have {})", self.pkg.exports.len())));
        }
        self.pkg.find_export(what, None).ok_or_else(|| Error::Format(format!("no export named {what}")))
    }

    // ----- rename / delete ------------------------------------------------

    pub fn rename(&mut self, i: usize, new_name: &str) -> Result<()> {
        let outer = self.pkg.exports[i].outer;
        let clash = (0..self.pkg.exports.len()).any(|j| j != i && self.pkg.exports[j].outer == outer && self.pkg.object_name(PackageIndex::export(j)).eq_ignore_ascii_case(new_name));
        if clash {
            return Err(Error::Format(format!("an object called {new_name} already exists in the same outer")));
        }
        self.snapshot(i);
        let n = self.pkg.intern_fname(new_name);
        self.pkg.exports[i].object_name = n;
        Ok(())
    }

    /// Children (transitively) of export `i`.
    pub fn children(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for j in 0..self.pkg.exports.len() {
            let mut cur = self.pkg.exports[j].outer;
            let mut guard = 0;
            while let Some(o) = cur.export_index() {
                if o == i {
                    out.push(j);
                    break;
                }
                cur = self.pkg.exports[o].outer;
                guard += 1;
                if guard > 64 {
                    break;
                }
            }
        }
        out
    }

    /// Turn export `i` (and its sub-objects) into cooker-style placeholders
    /// and clear every reference to them. Returns the number of references
    /// cleared.
    pub fn delete(&mut self, i: usize) -> Result<usize> {
        let mut victims = self.children(i);
        victims.push(i);
        let victim_set: HashSet<PackageIndex> = victims.iter().map(|&v| PackageIndex::export(v)).collect();
        let none = self.pkg.intern_fname("None");
        for &v in &victims {
            self.snapshot(v);
        }
        for &v in &victims {
            let e = &mut self.pkg.exports[v];
            e.class = PackageIndex::NONE;
            e.super_ = PackageIndex::NONE;
            e.outer = PackageIndex::NONE;
            e.archetype = PackageIndex::NONE;
            e.object_name = none;
            e.object_flags = 0;
            e.export_flags = 0;
            e.serial_size = 0;
            self.pkg.export_data[v] = Vec::new();
            self.objects.insert(v, Parsed::Empty);
            self.dirty.remove(&v);
        }
        let mut cleared = 0;
        for j in 0..self.pkg.exports.len() {
            let e = &self.pkg.exports[j];
            if ![e.class, e.super_, e.archetype].iter().any(|r| victim_set.contains(r)) {
                continue;
            }
            self.snapshot(j);
            let e = &mut self.pkg.exports[j];
            for r in [&mut e.class, &mut e.super_, &mut e.archetype] {
                if victim_set.contains(r) {
                    *r = PackageIndex::NONE;
                    cleared += 1;
                }
            }
        }
        struct Clear<'s> {
            victims: &'s HashSet<PackageIndex>,
            n: usize,
        }
        impl Visitor for Clear<'_> {
            fn name(&mut self, _: &mut FName) {}
            fn index(&mut self, i: &mut PackageIndex) {
                if self.victims.contains(i) {
                    *i = PackageIndex::NONE;
                    self.n += 1;
                }
            }
        }
        for j in 0..self.pkg.exports.len() {
            if victim_set.contains(&PackageIndex::export(j)) {
                continue;
            }
            let touches = match self.parsed(j) {
                Ok(Parsed::Object(o)) => references(o).iter().any(|r| victim_set.contains(r)),
                _ => false,
            };
            if !touches {
                continue;
            }
            self.snapshot(j);
            if let Ok(Parsed::Object(o)) = self.parsed(j) {
                let mut c = Clear { victims: &victim_set, n: 0 };
                o.visit(&mut c);
                if c.n > 0 {
                    cleared += c.n;
                    self.dirty.insert(j);
                }
            }
        }
        Ok(cleared)
    }

    // ----- copy -------------------------------------------------------------

    /// The table entry of export `i`, recorded for undo before it changes.
    pub fn export_mut(&mut self, i: usize) -> Result<&mut ObjectExport> {
        if i >= self.pkg.exports.len() {
            return Err(Error::Format(format!("no export {i}")));
        }
        self.snapshot(i);
        Ok(&mut self.pkg.exports[i])
    }

    /// Append an export (recorded for undo by truncation). Returns its index.
    /// A copy of export `i` next to it, named `<name>_copy` (or `_copy2`…):
    /// same class, outer, archetype and flags, the same serialized payload
    /// (references keep pointing where the original's do). Sub-objects are
    /// not copied. Returns the new export's index.
    pub fn duplicate(&mut self, i: usize) -> Result<usize> {
        self.flush();
        let src = self.pkg.exports.get(i).cloned().ok_or_else(|| Error::Format(format!("no export {i}")))?;
        let base = self.pkg.object_name(PackageIndex::export(i));
        let taken = |ed: &Self, n: &str| (0..ed.pkg.exports.len()).any(|j| ed.pkg.exports[j].outer == src.outer && ed.pkg.object_name(PackageIndex::export(j)).eq_ignore_ascii_case(n));
        let mut name = format!("{base}_copy");
        let mut k = 2;
        while taken(self, &name) {
            name = format!("{base}_copy{k}");
            k += 1;
        }
        let data = self.pkg.export_data.get(i).cloned().unwrap_or_default();
        let export = ObjectExport { object_name: self.pkg.intern_fname(&name), ..src };
        let d = self.add_export(export, data);
        self.clear_net_index(d)?;
        Ok(d)
    }

    /// A copy of export `i` and its sub-objects in this package, under
    /// `outer` (default: `i`'s own) and with `i`'s name (the caller renames
    /// it): references among them point at the copies, every other
    /// reference stays where the original's points. NetIndex -1 on every
    /// copy. Returns the copy of `i`.
    pub fn clone_tree(&mut self, i: usize, outer: Option<PackageIndex>) -> Result<usize> {
        if i >= self.pkg.exports.len() {
            return Err(Error::Format(format!("no export {i}")));
        }
        self.flush();
        let mut originals = vec![i];
        originals.extend(self.children(i));
        let mut map: HashMap<PackageIndex, PackageIndex> = HashMap::new();
        for &o in &originals {
            let export = self.pkg.exports[o].clone();
            let d = self.pkg.add_export(export, Vec::new());
            map.insert(PackageIndex::export(o), d);
        }
        struct Remap<'s>(&'s HashMap<PackageIndex, PackageIndex>);
        impl Visitor for Remap<'_> {
            fn name(&mut self, _: &mut FName) {}
            fn index(&mut self, i: &mut PackageIndex) {
                if let Some(m) = self.0.get(i) {
                    *i = *m;
                }
            }
        }
        for &o in &originals {
            let d = map[&PackageIndex::export(o)].export_index().unwrap();
            {
                let e = &mut self.pkg.exports[d];
                for r in [&mut e.class, &mut e.super_, &mut e.outer, &mut e.archetype] {
                    if let Some(m) = map.get(r) {
                        *r = *m;
                    }
                }
                if let (true, Some(out)) = (o == i, outer) {
                    e.outer = out;
                }
            }
            let out = match self.parsed(o)?.clone() {
                Parsed::Object(mut obj) => {
                    obj.net_index = -1;
                    obj.visit(&mut Remap(&map));
                    Parsed::Object(obj)
                }
                Parsed::Script(_) => return Err(Error::Format(format!("{} is a script object and cannot be copied", self.pkg.full_name(PackageIndex::export(o))))),
                other => other,
            };
            let data = write_parsed(&out, self.layout, none_name(&self.pkg));
            self.pkg.set_export_data(d, data);
            self.objects.insert(d, out);
            self.dirty.insert(d);
        }
        Ok(map[&PackageIndex::export(i)].export_index().unwrap())
    }

    /// Give a new object no NetIndex (-1): a copy must not share the
    /// original's, which identifies it over the network.
    pub fn clear_net_index(&mut self, i: usize) -> Result<()> {
        if let Ok(Parsed::Object(o)) = self.parsed(i) {
            if o.net_index != -1 {
                let mut o = o.clone();
                o.net_index = -1;
                self.replace_object(i, o)?;
            }
        }
        Ok(())
    }

    /// A new group (`Package` export) named `name` under `outer` (null: top level).
    pub fn add_group(&mut self, name: &str, outer: PackageIndex) -> Result<usize> {
        if (0..self.pkg.exports.len()).any(|j| self.pkg.exports[j].outer == outer && self.pkg.object_name(PackageIndex::export(j)).eq_ignore_ascii_case(name)) {
            return Err(Error::Format(format!("{name} already exists there")));
        }
        let core = self.pkg.add_import("Core", "Package", PackageIndex::NONE, "Core");
        let class = self.pkg.add_import("Core", "Class", core, "Package");
        // What the cooker writes for a group: no net index, no properties.
        let none = self.pkg.intern_fname("None");
        let mut data = Vec::with_capacity(12);
        data.extend_from_slice(&(-1i32).to_le_bytes());
        data.extend_from_slice(&(none.index as i32).to_le_bytes());
        data.extend_from_slice(&(none.number as i32).to_le_bytes());
        let flags = tempest_upk::flags::rf::PUBLIC | tempest_upk::flags::rf::LOAD_CONTEXT_FLAGS;
        let export = ObjectExport { class, outer, object_name: self.pkg.intern_fname(name), object_flags: flags, ..Default::default() };
        Ok(self.add_export(export, data))
    }

    pub fn add_export(&mut self, export: ObjectExport, data: Vec<u8>) -> usize {
        let idx = self.pkg.add_export(export, data);
        let i = idx.export_index().unwrap();
        self.dirty.insert(i);
        i
    }

    /// Ensure `src`'s import `idx` (with its outer chain) exists here.
    pub fn ensure_import(&mut self, src: &Package, idx: PackageIndex) -> PackageIndex {
        let Some(ii) = idx.import_index() else { return PackageIndex::NONE };
        let imp = src.imports[ii].clone();
        let outer = if imp.outer.is_import() {
            self.ensure_import(src, imp.outer)
        } else if let Some(o) = imp.outer.export_index() {
            // Inside a group the source exports: the same group here, else
            // an import of it (never no outer, which would name a package).
            let path = src.object_path(imp.outer);
            match self.pkg.find_export(&path, Some(&src.class_name_of(imp.outer))) {
                Some(e) => PackageIndex::export(e),
                None => self.import_chain(src, o),
            }
        } else {
            PackageIndex::NONE
        };
        let class_package = src.fname_to_string(imp.class_package);
        let class_name = src.fname_to_string(imp.class_name);
        let name = src.fname_to_string(imp.object_name);
        self.pkg.add_import(&class_package, &class_name, outer, &name)
    }

    /// An import here of export `j` of the package `src`, its outer chain
    /// as imports too (for objects whose top-level outer is a group the
    /// package exports, as cooked content keeps its original package).
    fn import_chain(&mut self, src: &Package, j: usize) -> PackageIndex {
        let e = &src.exports[j];
        let outer = if e.outer.is_import() {
            self.ensure_import(src, e.outer)
        } else if let Some(o) = e.outer.export_index() {
            self.import_chain(src, o)
        } else {
            PackageIndex::NONE
        };
        let class_name = src.class_name_of(PackageIndex::export(j));
        let class_package = if e.class.is_import() { src.outermost_name(e.class) } else { "Core".to_string() };
        let name = src.object_name(PackageIndex::export(j));
        self.pkg.add_import(&class_package, &class_name, outer, &name)
    }

    /// An import here of export `j` of `src` (a script object, or any object
    /// of another package), with its outer chain.
    pub fn import_for_export(&mut self, src: &Editor, j: usize) -> PackageIndex {
        let sp = &src.pkg;
        let e = &sp.exports[j];
        let outer = if let Some(o) = e.outer.export_index() {
            self.import_for_export(src, o)
        } else if e.outer.is_import() {
            self.ensure_import(sp, e.outer)
        } else {
            // Top level: the source package itself.
            self.pkg.add_import("Core", "Package", PackageIndex::NONE, &src.name)
        };
        let class_name = sp.class_name_of(PackageIndex::export(j));
        // A class of `src` itself (a script package's default objects and
        // component templates) lives in `src`; the outermost name of an
        // export is only the export's own top-level object.
        let class_package = if e.class.is_null() {
            "Core".to_string()
        } else if e.class.is_import() {
            sp.outermost_name(e.class)
        } else {
            src.name.clone()
        };
        let name = sp.object_name(PackageIndex::export(j));
        self.pkg.add_import(&class_package, &class_name, outer, &name)
    }

    /// Copy export `src_i` of `src`. `dst_outer`: `Some` places the copy
    /// under that object (`None` = top level), `None` keeps the source's
    /// outer chain (package groups are recreated). `deep` also copies every
    /// referenced export of `src`, otherwise references to objects the
    /// destination lacks are cleared. Returns the new export and warnings.
    pub fn copy_from(&mut self, src: &mut Editor, src_i: usize, dst_outer: Option<PackageIndex>, deep: bool) -> Result<(PackageIndex, Vec<String>)> {
        self.copy_with(src, src_i, dst_outer, if deep { CopyMode::Deep } else { CopyMode::Clear })
    }

    /// [`Editor::copy_from`] with the choice of what happens to references
    /// to other exports of `src` ([`CopyMode`]).
    pub fn copy_with(&mut self, src: &mut Editor, src_i: usize, dst_outer: Option<PackageIndex>, mode: CopyMode) -> Result<(PackageIndex, Vec<String>)> {
        self.copy_into(src, src_i, dst_outer, mode, None)
    }

    /// Make export `into` a copy of export `src_i` of `src` (same class):
    /// its payload is replaced by the source's with every reference remapped
    /// like [`Editor::copy_with`] does, while its name, outer, archetype,
    /// flags and NetIndex stay, so whatever refers to it now gets the
    /// source's content. Returns warnings.
    pub fn replace_with(&mut self, src: &mut Editor, src_i: usize, into: usize, mode: CopyMode) -> Result<Vec<String>> {
        if into >= self.pkg.exports.len() {
            return Err(Error::Format(format!("no export {into}")));
        }
        let (a, b) = (src.pkg.class_name_of(PackageIndex::export(src_i)), self.pkg.class_name_of(PackageIndex::export(into)));
        if !a.eq_ignore_ascii_case(&b) {
            return Err(Error::Format(format!("{} is a {a}, {} a {b}: replace with an object of the same class", src.pkg.object_path(PackageIndex::export(src_i)), self.pkg.object_path(PackageIndex::export(into)))));
        }
        let net_index = match self.parsed(into)? {
            Parsed::Object(o) => Some(o.net_index),
            _ => None,
        };
        self.snapshot(into);
        let (_, warnings) = self.copy_into(src, src_i, None, mode, Some(into))?;
        if let (Some(n), Some(Parsed::Object(o))) = (net_index, self.objects.get(&into)) {
            let mut o = o.clone();
            o.net_index = n;
            self.objects.insert(into, Parsed::Object(o));
        }
        self.dirty.insert(into);
        Ok(warnings)
    }

    fn copy_into(&mut self, src: &mut Editor, src_i: usize, dst_outer: Option<PackageIndex>, mode: CopyMode, into: Option<usize>) -> Result<(PackageIndex, Vec<String>)> {
        let mut warnings = Vec::new();
        let mut map: HashMap<usize, PackageIndex> = HashMap::new();
        let mut queue: VecDeque<usize> = VecDeque::new();
        let reserve = |ed: &mut Editor, src: &Editor, j: usize, map: &mut HashMap<usize, PackageIndex>, queue: &mut VecDeque<usize>| -> PackageIndex {
            if let Some(&d) = map.get(&j) {
                return d;
            }
            let sp = &src.pkg;
            let e = &sp.exports[j];
            let name = sp.object_name(PackageIndex::export(j));
            let export = ObjectExport { object_name: ed.pkg.intern_fname(&name), object_flags: e.object_flags, export_flags: e.export_flags, generation_net_object_count: e.generation_net_object_count.clone(), package_guid: e.package_guid, package_flags: e.package_flags, ..Default::default() };
            let d = ed.pkg.add_export(export, Vec::new());
            map.insert(j, d);
            queue.push_back(j);
            d
        };
        let root = match into {
            Some(d) => {
                map.insert(src_i, PackageIndex::export(d));
                queue.push_back(src_i);
                PackageIndex::export(d)
            }
            None => reserve(self, src, src_i, &mut map, &mut queue),
        };
        while let Some(j) = queue.pop_front() {
            let d = map[&j].export_index().unwrap();
            if into == Some(d) {
                // The replaced export keeps its own table entry.
                let parsed = src.parsed(j)?.clone();
                let out = self.remap_payload(src, j, parsed, mode, src_i, &mut map, &mut queue, &mut warnings)?;
                let none = none_name(&self.pkg);
                let data = write_parsed(&out, self.layout, none);
                self.pkg.set_export_data(d, data);
                self.objects.insert(d, out);
                continue;
            }
            let sp_class = src.pkg.exports[j].class;
            let sp_super = src.pkg.exports[j].super_;
            let sp_outer = src.pkg.exports[j].outer;
            let sp_arch = src.pkg.exports[j].archetype;
            // Table references.
            let mut table = Vec::new();
            for (k, r) in [sp_class, sp_super, sp_outer, sp_arch].into_iter().enumerate() {
                let mapped = match dst_outer {
                    Some(o) if k == 2 && j == src_i => o,
                    _ => self.map_ref(src, r, mode, src_i, &mut map, &mut queue, &mut warnings, k == 2),
                };
                table.push(mapped);
            }
            {
                let e = &mut self.pkg.exports[d];
                e.class = table[0];
                e.super_ = table[1];
                e.outer = table[2];
                e.archetype = table[3];
            }
            // Payload.
            let parsed = src.parsed(j)?.clone();
            let out = self.remap_payload(src, j, parsed, mode, src_i, &mut map, &mut queue, &mut warnings)?;
            let none = none_name(&self.pkg);
            let data = write_parsed(&out, self.layout, none);
            self.pkg.set_export_data(d, data);
            self.objects.insert(d, out);
        }
        self.inline_moved_textures(src, &map, &mut warnings);
        self.copy_shader_maps(src, &map, &mut warnings);
        Ok((root, warnings))
    }

    /// Copied materials bring their compiled shaders: a cooked material is
    /// drawn with the shader map its package's shader cache holds for it, so
    /// without one here the game falls back to the default material. A
    /// material brings every map compiled from it (its own and the static
    /// permutations of its instances in `src`), an instance with static
    /// parameters its own.
    fn copy_shader_maps(&mut self, src: &mut Editor, map: &HashMap<usize, PackageIndex>, warnings: &mut Vec<String>) {
        let mut copied: Vec<usize> = map.keys().copied().collect();
        copied.sort_unstable();
        let wants = ShaderWants::of(src, copied);
        self.pull_shader_maps(&src.pkg, &src.name, &wants, warnings);
    }

    /// Bring from `src` the compiled shaders of every material of this
    /// package that has none here (materials copied before copies brought
    /// them, or by other means). Returns the maps and shaders added, summed
    /// over the platforms, and warnings.
    pub fn adopt_shader_maps(&mut self, src: &Editor) -> (crate::shadercache::Copied, Vec<String>) {
        let all: Vec<usize> = (0..self.pkg.exports.len()).filter(|&i| self.pkg.class_name_of(PackageIndex::export(i)).to_ascii_lowercase().contains("material")).collect();
        let mut wants = ShaderWants::of(self, all);
        // Only what has no map here: a master material both packages use has other static permutations in `src`.
        let here: Vec<_> = crate::shadercache::package_caches(&self.pkg).into_iter().filter_map(|c| c.ok()).flat_map(|c| c.material_maps).map(|m| (m.key.base_material_id, m.material_id)).collect();
        wants.materials.retain(|(_, res)| !here.iter().any(|h| res.contains(&h.0) || res.contains(&h.1)));
        wants.bases = wants.materials.iter().flat_map(|m| m.1.iter().copied()).collect();
        let mut warnings = Vec::new();
        let total = self.pull_shader_maps(&src.pkg, &src.name, &wants, &mut warnings);
        (total, warnings)
    }

    /// Give material `i` shaders of its own: its base pass pixel shaders
    /// with `stage` applied to the colour they output, on every platform
    /// the package has a cache for. The material (and the instances here
    /// that have a static permutation of it) gets a new identity, so the
    /// game does not draw it with the maps another loaded package holds
    /// for the original. `code_of` gives a shader's bytecode
    /// (platform, id). Returns the maps and shaders added and warnings.
    pub fn stage_material(&mut self, i: usize, stage: crate::shader_patch::Stage, code_of: &dyn Fn(u8, &tempest_upk::io::Guid) -> Option<Vec<u8>>) -> Result<(crate::shadercache::Copied, Vec<String>)> {
        use crate::shader_patch::{instructions_sm3, instructions_sm5, stage_sm3, stage_sm5};
        use crate::shadercache::{cache_exports, derive_maps, package_caches, NewShader};
        use md5::{Digest as _, Md5};
        use tempest_upk::io::Guid;
        let derived = |g: &Guid| {
            let mut h = Md5::new();
            for v in [g.a, g.b, g.c, g.d] {
                h.update(v.to_le_bytes());
            }
            h.update(format!("tempest stage {stage:?}"));
            let d = h.finalize();
            let u = |k: usize| u32::from_le_bytes([d[k], d[k + 1], d[k + 2], d[k + 3]]);
            Guid { a: u(0), b: u(4), c: u(8), d: u(12) }
        };
        let Parsed::Object(o) = self.parsed(i)?.clone() else { return Err(Error::Format("not an object".into())) };
        let crate::object::Native::Material(m) = &o.native else {
            return Err(Error::Format(format!("{} is not a material (stage the material an instance is made from)", self.pkg.object_path(PackageIndex::export(i)))));
        };
        let rebase: HashMap<Guid, Guid> = m.resources.iter().map(|r| (r.1.id, derived(&r.1.id))).collect();
        let mut warnings = Vec::new();
        let mut total = crate::shadercache::Copied::default();
        let caches = package_caches(&self.pkg);
        for ((ci, platform), cache) in cache_exports(&self.pkg).into_iter().zip(caches) {
            let cache = cache?;
            // The base pass pixel shaders of the material's maps.
            let mut shaders: Vec<NewShader> = Vec::new();
            let mut failed: Vec<String> = Vec::new();
            for map in cache.material_maps.iter().filter(|m| rebase.contains_key(&m.key.base_material_id) || rebase.contains_key(&m.material_id)) {
                for (ty, id) in map.mesh_maps.iter().flat_map(|mm| mm.shaders.iter()) {
                    if !ty.to_ascii_lowercase().starts_with("tbasepasspixelshader") || shaders.iter().any(|s| s.of == *id) {
                        continue;
                    }
                    let made = code_of(platform, id).ok_or_else(|| "its code is not in the shader code storage".to_string()).and_then(|code| if platform == 0 { stage_sm3(&code, stage).map(|c| (instructions_sm3(&c), c)) } else { stage_sm5(&code, stage).map(|c| (instructions_sm5(&c), c)) });
                    match made {
                        Ok((num_instructions, code)) => shaders.push(NewShader { of: *id, id: derived(id), code, num_instructions }),
                        Err(e) if !failed.contains(&e) => failed.push(e),
                        Err(_) => {}
                    }
                }
            }
            for e in failed {
                warnings.push(format!("platform {platform}: some shaders were left as they are ({e})"));
            }
            self.snapshot(ci);
            let n = derive_maps(&mut self.pkg, ci, &rebase, &shaders)?;
            if n.maps == 0 {
                warnings.push(format!("platform {platform}: this package's shader cache has no shaders for the material (copy it from the package that has them first)"));
            }
            self.objects.remove(&ci);
            self.dirty.insert(ci);
            total.maps += n.maps;
            total.shaders += n.shaders;
        }
        if total.maps == 0 {
            return Err(Error::Format("this package holds no compiled shaders for the material".into()));
        }
        // The material, and the static permutations of it here, under the new identity.
        let mut o = o;
        if let crate::object::Native::Material(m) = &mut o.native {
            for r in &mut m.resources {
                r.1.id = rebase[&r.1.id];
            }
        }
        self.replace_object(i, o)?;
        for j in 0..self.pkg.exports.len() {
            if !self.pkg.class_name_of(PackageIndex::export(j)).to_ascii_lowercase().starts_with("materialinstance") {
                continue;
            }
            let Ok(Parsed::Object(o)) = self.parsed(j) else { continue };
            let mut o = o.clone();
            let crate::object::Native::MaterialInstance(mi) = &mut o.native else { continue };
            let mut changed = false;
            for p in &mut mi.permutations {
                if let Some(new) = rebase.get(&p.2.base_material_id) {
                    p.2.base_material_id = *new;
                    changed = true;
                }
            }
            if changed {
                self.replace_object(j, o)?;
            }
        }
        Ok((total, warnings))
    }

    fn pull_shader_maps(&mut self, sp: &Package, src_name: &str, wants: &ShaderWants, warnings: &mut Vec<String>) -> crate::shadercache::Copied {
        use crate::shadercache::{cache_exports, copy_maps, map_key};
        let mut total = crate::shadercache::Copied::default();
        if wants.bases.is_empty() && wants.keys.is_empty() {
            return total;
        }
        let want = |m: &crate::shadercache::MaterialShaderMap| wants.bases.iter().any(|b| *b == m.key.base_material_id || *b == m.material_id) || wants.ids.contains(&m.material_id) || wants.keys.contains(&map_key(&m.key, sp));
        for (ci, platform) in cache_exports(sp) {
            if let Some((di, _)) = cache_exports(&self.pkg).into_iter().find(|c| c.1 == platform) {
                self.snapshot(di);
            }
            match copy_maps(&mut self.pkg, sp, ci, &want) {
                Ok(Some((di, n))) => {
                    self.objects.remove(&di);
                    self.dirty.insert(di);
                    total.maps += n.maps;
                    total.shaders += n.shaders;
                }
                Ok(None) => {}
                Err(e) => warnings.push(format!("the materials' compiled shaders were not copied ({e}): the game may draw them with its default material")),
            }
        }
        // A material whose shaders are in neither package (compiled into another one's cache).
        let here: Vec<_> = crate::shadercache::package_caches(&self.pkg).into_iter().filter_map(|c| c.ok()).flat_map(|c| c.material_maps).map(|m| (m.key.base_material_id, m.material_id)).collect();
        for (name, res) in &wants.materials {
            if !res.is_empty() && !here.iter().any(|h| res.contains(&h.0) || res.contains(&h.1)) {
                warnings.push(format!("{name}: {src_name} holds no compiled shaders for it, so none were copied; the game finds them only while the package that has them is loaded"));
            }
        }
        total
    }

    /// Copied textures whose engine path changed (top-level objects, light
    /// maps above all, take this package's name) are no longer found in the
    /// texture file caches, which are addressed by that path: the game fails
    /// to load them ("Could not get entry for texture"). Their cached mips
    /// are stored inline instead.
    fn inline_moved_textures(&mut self, src: &Editor, map: &HashMap<usize, PackageIndex>, warnings: &mut Vec<String>) {
        let Some(ts) = self.textures.clone() else { return };
        let mut pairs: Vec<(usize, usize)> = map.iter().filter_map(|(&j, d)| Some((j, d.export_index()?))).collect();
        pairs.sort_unstable();
        for (j, d) in pairs {
            let Some(Parsed::Object(o)) = self.objects.get(&d) else { continue };
            if !matches!(o.native, crate::object::Native::Texture2D(_)) {
                continue;
            }
            let from = crate::texture_ops::engine_path(&src.pkg, &src.name, j);
            if from.eq_ignore_ascii_case(&crate::texture_ops::engine_path(&self.pkg, &self.name, d)) {
                continue;
            }
            let mut o = o.clone();
            match crate::texture_ops::inline_cached_mips(&mut self.pkg, &mut o, &ts, &from, src.obscured) {
                Ok(0) => {}
                Ok(_) => {
                    if let Err(e) = self.replace_object(d, o) {
                        warnings.push(format!("{from}: {e}"));
                    }
                }
                Err(e) => warnings.push(format!("{from}: {e}; the copy's mips stay in the texture cache under a name the game does not find")),
            }
        }
    }

    /// Export `j` of `src`'s payload with its names and references made
    /// valid here (see [`Editor::map_ref`]).
    #[allow(clippy::too_many_arguments)]
    fn remap_payload(&mut self, src: &Editor, j: usize, parsed: Parsed, mode: CopyMode, src_i: usize, map: &mut HashMap<usize, PackageIndex>, queue: &mut VecDeque<usize>, warnings: &mut Vec<String>) -> Result<Parsed> {
        Ok(match parsed {
            Parsed::Object(mut o) => {
                o.net_index = -1;
                let mut names: Vec<(FName, String)> = Vec::new();
                {
                    struct Collect<'s>(&'s Package, &'s mut Vec<(FName, String)>);
                    impl Visitor for Collect<'_> {
                        fn name(&mut self, n: &mut FName) {
                            self.1.push((*n, self.0.fname_to_string(*n)));
                        }
                        fn index(&mut self, _: &mut PackageIndex) {}
                    }
                    let mut c = Collect(&src.pkg, &mut names);
                    o.visit(&mut c);
                }
                let name_map: HashMap<FName, FName> = names.into_iter().map(|(n, text)| (n, self.pkg.intern_fname(&text))).collect();
                let mut refs: Vec<PackageIndex> = Vec::new();
                {
                    struct CollectRefs<'s>(&'s mut Vec<PackageIndex>);
                    impl Visitor for CollectRefs<'_> {
                        fn name(&mut self, _: &mut FName) {}
                        fn index(&mut self, i: &mut PackageIndex) {
                            self.0.push(*i);
                        }
                    }
                    o.visit(&mut CollectRefs(&mut refs));
                }
                let mut ref_map: HashMap<PackageIndex, PackageIndex> = HashMap::new();
                for r in refs {
                    if let std::collections::hash_map::Entry::Vacant(e) = ref_map.entry(r) {
                        let m = self.map_ref(src, r, mode, src_i, map, queue, warnings, false);
                        e.insert(m);
                    }
                }
                struct Remap<'s>(&'s HashMap<FName, FName>, &'s HashMap<PackageIndex, PackageIndex>);
                impl Visitor for Remap<'_> {
                    fn name(&mut self, n: &mut FName) {
                        if let Some(m) = self.0.get(n) {
                            *n = *m;
                        }
                    }
                    fn index(&mut self, i: &mut PackageIndex) {
                        if let Some(m) = self.1.get(i) {
                            *i = *m;
                        }
                    }
                }
                o.visit(&mut Remap(&name_map, &ref_map));
                Parsed::Object(o)
            }
            Parsed::Empty => Parsed::Empty,
            Parsed::Raw { data, error } => {
                warnings.push(format!("{}: copied verbatim (references inside not remapped: {error})", src.pkg.full_name(PackageIndex::export(j))));
                Parsed::Raw { data, error }
            }
            Parsed::Script(_) => return Err(Error::Format(format!("{} is a script object and cannot be copied", src.pkg.full_name(PackageIndex::export(j))))),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn map_ref(&mut self, src: &Editor, r: PackageIndex, mode: CopyMode, root: usize, map: &mut HashMap<usize, PackageIndex>, queue: &mut VecDeque<usize>, warnings: &mut Vec<String>, is_outer: bool) -> PackageIndex {
        let deep = matches!(mode, CopyMode::Deep | CopyMode::Placed);
        if r.is_null() {
            return PackageIndex::NONE;
        }
        if r.is_import() {
            return self.map_import(src, r, mode, root, map, queue, warnings);
        }
        let j = r.export_index().unwrap();
        if let Some(&d) = map.get(&j) {
            return d;
        }
        let sp = &src.pkg;
        let class_name = sp.class_name_of(PackageIndex::export(j));
        let script = sp.exports[j].class.is_null() || kind_from_type_name(&class_name).is_some() || ["Function", "State", "ScriptStruct", "Enum", "Const"].iter().any(|c| c.eq_ignore_ascii_case(&class_name));
        if script {
            return self.import_for_export(src, j);
        }
        // Sub-objects of the copied object always come along.
        let inside = {
            let mut o = sp.exports[j].outer;
            let mut guard = 0;
            while let Some(k) = o.export_index() {
                if k == root || guard > 64 {
                    break;
                }
                o = sp.exports[k].outer;
                guard += 1;
            }
            o.export_index() == Some(root)
        };
        let placed = mode == CopyMode::Placed;
        if placed && !inside && !is_outer {
            // Whatever else lives in the copied actor's level is that level's.
            let level = sp.exports[root].outer;
            let mut o = PackageIndex::export(j);
            let mut guard = 0;
            while !o.is_null() && o != level && guard < 64 {
                o = o.export_index().map(|k| sp.exports[k].outer).unwrap_or_default();
                guard += 1;
            }
            if (!level.is_null() && o == level) || LEVEL_CLASSES.iter().any(|c| self.db.class_is_a(&class_name, c)) {
                return PackageIndex::NONE;
            }
        }
        // Light and shadow maps belong to one placement: a copy's are its
        // own, even where this package has maps of the same name.
        let baked = ["LightMapTexture2D", "ShadowMapTexture2D", "ShadowMap2D", "ShadowMap1D"].iter().any(|c| self.db.class_is_a(&class_name, c));
        // Already present here at the same path?
        if !(placed && inside) && !baked {
            let path = sp.object_path(PackageIndex::export(j));
            if let Some(existing) = self.pkg.find_export(&path, Some(&class_name)) {
                let d = PackageIndex::export(existing);
                map.insert(j, d);
                return d;
            }
        }
        if mode == CopyMode::Import && !inside && !is_outer && !class_name.eq_ignore_ascii_case("Package") {
            return self.import_for_export(src, j);
        }
        if deep || inside || is_outer || class_name.eq_ignore_ascii_case("Package") {
            let mut name = sp.object_name(PackageIndex::export(j));
            if baked && sp.exports[j].outer.is_null() {
                let base = name.clone();
                let mut n = 0;
                while self.pkg.find_export(&name, None).is_some() {
                    n += 1;
                    name = format!("{base}_copy{n}");
                }
            }
            let e = &sp.exports[j];
            let export = ObjectExport { object_name: self.pkg.intern_fname(&name), object_flags: e.object_flags, export_flags: e.export_flags, generation_net_object_count: e.generation_net_object_count.clone(), package_guid: e.package_guid, package_flags: e.package_flags, ..Default::default() };
            let d = self.pkg.add_export(export, Vec::new());
            map.insert(j, d);
            queue.push_back(j);
            d
        } else {
            warnings.push(format!("reference to {} cleared (not in destination; use deep copy)", sp.full_name(PackageIndex::export(j))));
            PackageIndex::NONE
        }
    }

    /// Import `r` of `src` made valid here. Content cooked into both
    /// packages is used as the export it is here; an import inside a group
    /// `src` exports (`ab_materials.mat.mat_x`, the group a forced export of
    /// the original package) keeps that outer chain, the groups coming
    /// along like any outer: an import without its outer would name a
    /// package, and the engine would load a `UPackage` where a material is
    /// expected.
    #[allow(clippy::too_many_arguments)]
    fn map_import(&mut self, src: &Editor, r: PackageIndex, mode: CopyMode, root: usize, map: &mut HashMap<usize, PackageIndex>, queue: &mut VecDeque<usize>, warnings: &mut Vec<String>) -> PackageIndex {
        let Some(ii) = r.import_index() else { return PackageIndex::NONE };
        let imp = src.pkg.imports[ii].clone();
        let class_name = src.pkg.fname_to_string(imp.class_name);
        if let Some(e) = self.pkg.find_export(&src.pkg.object_path(r), Some(&class_name)) {
            return PackageIndex::export(e);
        }
        let outer = if imp.outer.is_import() {
            self.map_import(src, imp.outer, mode, root, map, queue, warnings)
        } else if imp.outer.is_export() {
            self.map_ref(src, imp.outer, mode, root, map, queue, warnings, true)
        } else {
            PackageIndex::NONE
        };
        let class_package = src.pkg.fname_to_string(imp.class_package);
        let name = src.pkg.fname_to_string(imp.object_name);
        self.pkg.add_import(&class_package, &class_name, outer, &name)
    }

    // ----- properties -------------------------------------------------------

    /// Render a property (or the whole object when `path` is empty).
    pub fn get(&mut self, i: usize, path: &str) -> Result<String> {
        let obj = self.object(i)?.clone();
        let d = Dumper::new(&self.pkg);
        let mut out = String::new();
        if path.is_empty() {
            d.object(&obj, &mut out);
            return Ok(out);
        }
        let segs = parse_path(path)?;
        let v = find_value(&obj, &self.pkg, &segs).ok_or_else(|| Error::Format(format!("no property {path}")))?;
        match v {
            Found::Property(p) => d.property(p, 0, &mut out),
            Found::Value(v) => out.push_str(&d.scalar(v)),
        }
        Ok(out.trim_end().to_string())
    }

    /// Set a property by path from its text form.
    pub fn set(&mut self, i: usize, path: &str, text: &str) -> Result<()> {
        let segs = parse_path(path)?;
        let class = {
            let o = self.object(i)?;
            o.class
        };
        let mut obj = self.object(i)?.clone();
        set_value(self.db, &mut self.pkg, &mut obj, class, &segs, text)?;
        self.replace_object(i, obj)
    }

    /// The properties declared for the object (`path` empty) or for the
    /// struct at `path` that it does not store (so they have their default),
    /// which [`Editor::add_property`] can add: `(name, kind, type)`, `type`
    /// being the struct, enum or class it holds.
    pub fn missing_properties(&mut self, i: usize, path: &str) -> Result<Vec<(String, PropertyKind, String)>> {
        let db = self.db;
        let mut obj = self.object(i)?.clone();
        let segs = if path.trim().is_empty() { Vec::new() } else { parse_path(path)? };
        let (props, scope, is_class) = locate(db, &self.pkg, &mut obj.properties, obj.class, &segs)?;
        let Some(scope) = scope else { return Ok(Vec::new()) };
        let declared = if is_class { db.class_properties(scope) } else { db.struct_members(scope) };
        let mut out = Vec::new();
        for p in declared {
            if !db.should_serialize(p, false, true) {
                continue;
            }
            let name = db.name(p);
            if props.iter().any(|x| self.pkg.fname_to_string(x.name).eq_ignore_ascii_case(&name)) {
                continue;
            }
            let Some(kind) = db.property_kind(p) else { continue };
            if kind == PropertyKind::Map {
                continue;
            }
            let ty = db.property_ref1(p).map(|r| db.name(r)).unwrap_or_default();
            out.push((name, kind, ty));
        }
        out.sort_by_key(|x| x.0.to_ascii_lowercase());
        Ok(out)
    }

    /// Add property `name` (not stored yet) to the object (`path` empty) or to
    /// the struct at `path`. It starts at its class default where one is known
    /// (scalars of the class default objects), else at zero / none / empty,
    /// so adding it changes nothing until it is edited.
    pub fn add_property(&mut self, i: usize, path: &str, name: &str) -> Result<()> {
        let db = self.db;
        let mut obj = self.object(i)?.clone();
        let class = obj.class;
        let segs = if path.trim().is_empty() { Vec::new() } else { parse_path(path)? };
        let (props, scope, is_class) = locate(db, &self.pkg, &mut obj.properties, class, &segs)?;
        if props.iter().any(|x| self.pkg.fname_to_string(x.name).eq_ignore_ascii_case(name)) {
            return Err(Error::Format(format!("{name} is already set")));
        }
        let (mut prop, _) = new_property(db, &mut self.pkg, scope, name, 0)?;
        if let (true, Some(c)) = (is_class, scope) {
            if let Some(v) = db.cdo_scalar(c, name) {
                use crate::reflect::CdoValue;
                prop.value = match (v, prop.kind) {
                    (CdoValue::Int(x), PropertyKind::Int) => Value::Int(x),
                    (CdoValue::Float(x), PropertyKind::Float) => Value::Float(x),
                    (CdoValue::Bool(x), PropertyKind::Bool) => Value::Bool(x),
                    (CdoValue::Byte(x), PropertyKind::Byte) => Value::Byte(x),
                    (CdoValue::Name(n), PropertyKind::Byte) => Value::Enum(self.pkg.intern_fname(&n)),
                    (CdoValue::Name(n), PropertyKind::Name) => Value::Name(self.pkg.intern_fname(&n)),
                    (CdoValue::Str(x), PropertyKind::Str) => Value::Str(x),
                    (_, _) => prop.value,
                };
            }
        }
        props.push(prop);
        self.replace_object(i, obj)
    }

    /// Add, duplicate or remove an array element, or remove a property (back
    /// to its class default), at a property path (`Arr`, `S.Arr`, `Arr[2]`).
    pub fn edit_list(&mut self, i: usize, path: &str, op: ListOp) -> Result<()> {
        let segs = parse_path(path)?;
        let mut obj = self.object(i)?.clone();
        // An empty array gets an element at its default (there is nothing to copy).
        if let (ListOp::Add, Some((last, parent))) = (op, segs.split_last()) {
            let db = self.db;
            let (props, scope, _) = locate(db, &self.pkg, &mut obj.properties, obj.class, parent)?;
            let pos = props.iter().position(|p| self.pkg.fname_to_string(p.name).eq_ignore_ascii_case(&last.name));
            let empty = match pos.map(|k| &props[k].value) {
                Some(Value::Array(items)) => items.is_empty(),
                None => true,
                _ => false,
            };
            if empty {
                let adef = scope.and_then(|s| db.find_property(s, &last.name)).ok_or_else(|| Error::Format(format!("unknown property {}", last.name)))?;
                let elem = db.property_ref1(adef).ok_or_else(|| Error::Format("array element type unknown".into()))?;
                let kind = db.property_kind(elem).ok_or_else(|| Error::Format("array element type unknown".into()))?;
                let v = default_value(db, &mut self.pkg, kind, db.property_ref1(elem), 0)?;
                match pos {
                    Some(k) => {
                        if let Value::Array(items) = &mut props[k].value {
                            items.push(v);
                        }
                    }
                    None => {
                        let (mut prop, _) = new_property(db, &mut self.pkg, scope, &last.name, 0)?;
                        prop.value = Value::Array(vec![v]);
                        props.push(prop);
                    }
                }
                return self.replace_object(i, obj);
            }
        }
        edit_props(&self.pkg, &mut obj.properties, &segs, op)?;
        self.replace_object(i, obj)
    }

    // ----- save -------------------------------------------------------------

    /// Serialise every touched object into the package's export data (they
    /// stay dirty): for readers that work from `pkg` rather than the parsed
    /// objects, such as previews of unsaved edits.
    pub fn flush(&mut self) {
        let none = none_name(&self.pkg);
        let dirty: Vec<usize> = self.dirty.iter().copied().collect();
        for i in dirty {
            if let Some(p) = self.objects.get(&i) {
                let data = write_parsed(p, self.layout, none);
                self.pkg.set_export_data(i, data);
            }
        }
    }

    /// Write touched objects back and save, compressed like the original.
    pub fn save(&mut self, out: impl AsRef<Path>) -> Result<()> {
        self.flush();
        self.pkg.save(out, &WriteOptions { compress: self.was_compressed, obscure: self.obscured })?;
        self.dirty.clear();
        self.rebuilt = false;
        Ok(())
    }

    /// Write a copy of the package elsewhere ("Save as"): the edits stay
    /// unsaved, since the package's own file has not changed.
    pub fn save_copy(&mut self, out: impl AsRef<Path>) -> Result<()> {
        let bytes = self.bytes();
        std::fs::write(out, bytes)?;
        Ok(())
    }

    /// The bytes Save would write, without saving: the package stays dirty.
    pub fn bytes(&mut self) -> Vec<u8> {
        self.flush();
        self.pkg.to_bytes(&WriteOptions { compress: self.was_compressed, obscure: self.obscured })
    }

    /// The bytes Save would write, before compression: what a comparison
    /// (a delta, a change check) reads back. Compressing only to decompress
    /// again was most of the time a delta of an unsaved package took.
    pub fn bytes_uncompressed(&mut self) -> Vec<u8> {
        self.flush();
        let s = &self.pkg.summary;
        let kept = (s.compression_flags, s.package_flags, s.compressed_chunks.clone());
        let out = self.pkg.to_bytes(&WriteOptions { compress: false, obscure: false });
        let s = &mut self.pkg.summary;
        (s.compression_flags, s.package_flags, s.compressed_chunks) = kept;
        out
    }

    /// The package was saved to its own file: everything journaled so far is
    /// on disk now (undoing it will dirty the package again).
    pub fn mark_saved(&mut self) {
        self.end_undo();
        for e in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            e.saved = true;
        }
    }
}

// ----------------------------------------------------------------------------
// Property paths
// ----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub name: String,
    pub index: Option<usize>,
}

/// `Name`, `Name[3]`, `Outer.Inner[2].Leaf`.
pub fn parse_path(path: &str) -> Result<Vec<Segment>> {
    let mut out = Vec::new();
    for part in path.split('.') {
        let part = part.trim();
        if part.is_empty() {
            return Err(Error::Format(format!("bad property path {path}")));
        }
        if let Some(b) = part.find('[') {
            let idx = part[b + 1..].trim_end_matches(']').parse::<usize>().map_err(|_| Error::Format(format!("bad index in {part}")))?;
            out.push(Segment { name: part[..b].to_string(), index: Some(idx) });
        } else {
            out.push(Segment { name: part.to_string(), index: None });
        }
    }
    Ok(out)
}

pub enum Found<'v> {
    Property(&'v Property),
    Value(&'v Value),
}

fn find_in_list<'v>(props: &'v [Property], pkg: &Package, seg: &Segment, is_array_kind: impl Fn(&Property) -> bool) -> Option<Found<'v>> {
    let matches: Vec<&Property> = props.iter().filter(|p| pkg.fname_to_string(p.name).eq_ignore_ascii_case(&seg.name)).collect();
    let first = *matches.first()?;
    match seg.index {
        None => Some(Found::Property(first)),
        Some(ix) => {
            if is_array_kind(first) {
                match &first.value {
                    Value::Array(items) => items.get(ix).map(Found::Value),
                    _ => None,
                }
            } else {
                matches.into_iter().find(|p| p.array_index as usize == ix).map(Found::Property)
            }
        }
    }
}

pub fn find_value<'v>(obj: &'v Object, pkg: &Package, segs: &[Segment]) -> Option<Found<'v>> {
    let mut cur = find_in_list(&obj.properties, pkg, &segs[0], |p| p.kind == PropertyKind::Array)?;
    for seg in &segs[1..] {
        let value = match cur {
            Found::Property(p) => &p.value,
            Found::Value(v) => v,
        };
        cur = match value {
            Value::Struct(StructValue::Tagged(ps)) => find_in_list(ps, pkg, seg, |p| p.kind == PropertyKind::Array)?,
            Value::Struct(StructValue::Binary(ms)) => {
                let m = ms.iter().find(|m| m.name.eq_ignore_ascii_case(&seg.name))?;
                let ix = seg.index.unwrap_or(0);
                if m.kind == PropertyKind::Array {
                    match m.elems.first()? {
                        Value::Array(items) => Found::Value(items.get(ix)?),
                        _ => return None,
                    }
                } else {
                    Found::Value(m.elems.get(ix)?)
                }
            }
            _ => return None,
        };
    }
    Some(cur)
}

/// Parse a scalar from text according to the property kind.
fn parse_scalar(pkg: &mut Package, kind: PropertyKind, has_enum: bool, text: &str) -> Result<Value> {
    let t = text.trim();
    Ok(match kind {
        PropertyKind::Int => Value::Int(t.parse().map_err(|_| Error::Format(format!("not an integer: {t}")))?),
        PropertyKind::Float => Value::Float(t.parse().map_err(|_| Error::Format(format!("not a number: {t}")))?),
        PropertyKind::Bool => Value::Bool(matches!(t.to_ascii_lowercase().as_str(), "true" | "1" | "yes")),
        PropertyKind::Byte => {
            if has_enum || t.parse::<u8>().is_err() {
                Value::Enum(pkg.intern_fname(t))
            } else {
                Value::Byte(t.parse().unwrap())
            }
        }
        PropertyKind::Name => Value::Name(pkg.intern_fname(t.trim_matches('\''))),
        PropertyKind::Str => Value::Str(t.trim_matches('"').to_string()),
        PropertyKind::Object | PropertyKind::Component | PropertyKind::SafeObject | PropertyKind::Class | PropertyKind::Interface => {
            if t.eq_ignore_ascii_case("none") {
                Value::Object(PackageIndex::NONE)
            } else {
                // `Class'Path'` or `Path`.
                let (class, path) = match (t.find('\''), t.ends_with('\'')) {
                    (Some(q), true) => (Some(&t[..q]), &t[q + 1..t.len() - 1]),
                    _ => (None, t),
                };
                if let Some(e) = pkg.find_export(path, class) {
                    Value::Object(PackageIndex::export(e))
                } else if let Some(i) = pkg.find_import(path, class) {
                    Value::Object(PackageIndex::import(i))
                } else {
                    return Err(Error::Format(format!("no object {path} in this package (copy it in first)")));
                }
            }
        }
        PropertyKind::Delegate => Value::Delegate { object: PackageIndex::NONE, function: pkg.intern_fname(t) },
        PropertyKind::Struct | PropertyKind::Array | PropertyKind::Map => return Err(Error::Format("set a member or element, not the whole struct/array".into())),
    })
}

/// Create a tagged property for `name` declared in `scope`.
/// The value a property of `kind` (struct, enum or class `ref1`) has when
/// nothing sets it: zero, false, none, empty; an enum's first value; a struct
/// stored as binary in cooked packages (LinearColor, Vector, Guid…) as all its
/// members at their defaults, else a tagged struct with no fields (each at
/// its default).
pub(crate) fn default_value(db: &ClassDb, pkg: &mut Package, kind: PropertyKind, ref1: Option<ObjRef>, depth: usize) -> Result<Value> {
    Ok(match kind {
        PropertyKind::Int => Value::Int(0),
        PropertyKind::Float => Value::Float(0.0),
        PropertyKind::Bool => Value::Bool(false),
        PropertyKind::Byte => match ref1 {
            Some(e) => Value::Enum(pkg.intern_fname(db.enum_names(e).first().map(String::as_str).unwrap_or("None"))),
            None => Value::Byte(0),
        },
        PropertyKind::Name => Value::Name(pkg.intern_fname("None")),
        PropertyKind::Str => Value::Str(String::new()),
        PropertyKind::Array => Value::Array(Vec::new()),
        PropertyKind::Struct => match ref1 {
            Some(st) if db.struct_is_binary(st, true) && depth < 8 => {
                let mut members = Vec::new();
                for m in db.struct_members(st) {
                    let Some(mk) = db.property_kind(m) else { continue };
                    let v = default_value(db, pkg, mk, db.property_ref1(m), depth + 1)?;
                    let dim = db.array_dim(m).max(1) as usize;
                    members.push(Member { name: db.name(m), kind: mk, elems: vec![v; dim] });
                }
                Value::Struct(StructValue::Binary(members))
            }
            _ => Value::Struct(StructValue::Tagged(Vec::new())),
        },
        PropertyKind::Delegate => Value::Delegate { object: PackageIndex::NONE, function: pkg.intern_fname("None") },
        PropertyKind::Map => return Err(Error::Format("map properties cannot be created".into())),
        _ => Value::Object(PackageIndex::NONE),
    })
}

pub(crate) fn new_property(db: &ClassDb, pkg: &mut Package, scope: Option<ObjRef>, name: &str, array_index: i32) -> Result<(Property, Option<ObjRef>)> {
    let pdef = scope.and_then(|s| db.find_property(s, name)).ok_or_else(|| Error::Format(format!("unknown property {name} (not declared on this class)")))?;
    let kind = db.property_kind(pdef).unwrap();
    // Cooked packages tag component references as plain object properties
    // (no content package has a `ComponentProperty` name); the game warns
    // of a type mismatch otherwise.
    let kind = if kind == PropertyKind::Component { PropertyKind::Object } else { kind };
    let ref1 = db.property_ref1(pdef);
    let struct_name = if kind == PropertyKind::Struct { ref1.map(|s| pkg.intern_fname(&db.name(s))) } else { None };
    let enum_name = if kind == PropertyKind::Byte { Some(match ref1 { Some(e) => pkg.intern_fname(&db.name(e)), None => pkg.intern_fname("None") }) } else { None };
    let type_name = tag_type_name(pkg, kind);
    let value = default_value(db, pkg, kind, ref1, 0)?;
    Ok((Property { name: pkg.intern_fname(name), array_index, kind, type_name, struct_name, enum_name, value }, Some(pdef)))
}

fn set_in_list(db: &ClassDb, pkg: &mut Package, props: &mut Vec<Property>, scope: Option<ObjRef>, segs: &[Segment], text: &str) -> Result<()> {
    let seg = &segs[0];
    let pos = props.iter().position(|p| pkg.fname_to_string(p.name).eq_ignore_ascii_case(&seg.name) && (seg.index.is_none() || p.kind == PropertyKind::Array || p.array_index as usize == seg.index.unwrap_or(0)));
    let pdef = scope.and_then(|s| db.find_property(s, &seg.name));
    let pos = match pos {
        Some(p) => p,
        None => {
            let static_index = match (pdef.map(|p| db.property_kind(p)), seg.index) {
                (Some(Some(PropertyKind::Array)), _) | (_, None) => 0,
                (_, Some(ix)) => ix as i32,
            };
            let (p, _) = new_property(db, pkg, scope, &seg.name, static_index)?;
            props.push(p);
            props.len() - 1
        }
    };
    let prop = &mut props[pos];
    let kind = prop.kind;
    let has_enum = prop.enum_name.map(|e| !pkg.is_none(e)).unwrap_or(false) || pdef.and_then(|p| db.property_ref1(p)).is_some() && kind == PropertyKind::Byte;
    if segs.len() == 1 {
        if kind == PropertyKind::Array {
            let Some(ix) = seg.index else { return Err(Error::Format("give an element index to set an array element".into())) };
            let inner = pdef.and_then(|p| db.property_ref1(p));
            let ik = inner.and_then(|p| db.property_kind(p)).ok_or_else(|| Error::Format("array element type unknown".into()))?;
            let ienum = inner.and_then(|p| db.property_ref1(p)).is_some() && ik == PropertyKind::Byte;
            let v = parse_scalar(pkg, ik, ienum, text)?;
            if let Value::Array(items) = &mut prop.value {
                while items.len() <= ix {
                    items.push(v.clone());
                }
                items[ix] = v;
                return Ok(());
            }
            return Err(Error::Format("array value is raw; cannot edit".into()));
        }
        prop.value = parse_scalar(pkg, kind, has_enum, text)?;
        if let Value::Enum(_) = &prop.value {
            if prop.enum_name.map(|e| pkg.is_none(e)).unwrap_or(true) {
                if let Some(e) = pdef.and_then(|p| db.property_ref1(p)) {
                    prop.enum_name = Some(pkg.intern_fname(&db.name(e)));
                }
            }
        }
        return Ok(());
    }
    // Descend.
    let inner_scope = pdef.and_then(|p| db.property_ref1(p));
    match (&mut prop.value, kind) {
        (Value::Struct(StructValue::Tagged(ps)), PropertyKind::Struct) => set_in_list(db, pkg, ps, inner_scope, &segs[1..], text),
        (Value::Struct(StructValue::Binary(ms)), PropertyKind::Struct) => {
            let m = ms.iter_mut().find(|m| m.name.eq_ignore_ascii_case(&segs[1].name)).ok_or_else(|| Error::Format(format!("no member {}", segs[1].name)))?;
            if segs.len() != 2 {
                return Err(Error::Format("nested members inside binary structs are not editable yet".into()));
            }
            let mdef = inner_scope.and_then(|s| db.find_property(s, &m.name));
            let menum = mdef.and_then(|p| db.property_ref1(p)).is_some() && m.kind == PropertyKind::Byte;
            let ix = segs[1].index.unwrap_or(0);
            let v = parse_scalar(pkg, m.kind, menum, text)?;
            *m.elems.get_mut(ix).ok_or_else(|| Error::Format("index out of range".into()))? = v;
            Ok(())
        }
        (Value::Array(items), PropertyKind::Array) => {
            let ix = seg.index.ok_or_else(|| Error::Format("give an element index".into()))?;
            let inner = inner_scope.ok_or_else(|| Error::Format("array element type unknown".into()))?;
            let elem_scope = db.property_ref1(inner);
            let len = items.len();
            let it = items.get_mut(ix).ok_or_else(|| Error::Format(format!("array has {len} elements")))?;
            match it {
                Value::Struct(StructValue::Tagged(ps)) => set_in_list(db, pkg, ps, elem_scope, &segs[1..], text),
                _ => Err(Error::Format("element is not a struct".into())),
            }
        }
        _ => Err(Error::Format(format!("{} is not a struct or array", seg.name))),
    }
}

/// Structural edits of a property list (see `Editor::edit_list`).
#[derive(Clone, Copy, Debug)]
pub enum ListOp {
    /// Append a copy of the array's last element.
    Add,
    /// Insert a copy of element `n` after it.
    Duplicate(usize),
    /// Remove element `n`.
    Remove(usize),
    /// Remove the property itself: the object falls back to the class default.
    RemoveProperty,
}

/// The property list at `segs` (the object's own when empty, else the tagged
/// struct there, an array element's included) with the scope declaring its
/// properties and whether that scope is a class (else a struct).
fn locate<'p>(db: &ClassDb, pkg: &Package, props: &'p mut Vec<Property>, class: Option<ObjRef>, segs: &[Segment]) -> Result<(&'p mut Vec<Property>, Option<ObjRef>, bool)> {
    if segs.is_empty() {
        return Ok((props, class, true));
    }
    let mut cur: &'p mut Vec<Property> = props;
    let mut scope = class;
    for seg in segs {
        let pdef = scope.and_then(|s| db.find_property(s, &seg.name));
        let pos = cur
            .iter()
            .position(|p| pkg.fname_to_string(p.name).eq_ignore_ascii_case(&seg.name) && (seg.index.is_none() || p.kind == PropertyKind::Array || p.array_index as usize == seg.index.unwrap_or(0)))
            .ok_or_else(|| Error::Format(format!("{} is not set; add it first", seg.name)))?;
        let prop = &mut cur[pos];
        match (&mut prop.value, seg.index) {
            (Value::Struct(StructValue::Tagged(ps)), _) => {
                scope = pdef.and_then(|p| db.property_ref1(p));
                cur = ps;
            }
            (Value::Array(items), Some(ix)) => {
                let elem = pdef.and_then(|p| db.property_ref1(p));
                scope = elem.and_then(|e| db.property_ref1(e));
                let len = items.len();
                match items.get_mut(ix) {
                    Some(Value::Struct(StructValue::Tagged(ps))) => cur = ps,
                    Some(_) => return Err(Error::Format(format!("{}[{ix}] is not a struct", seg.name))),
                    None => return Err(Error::Format(format!("{} has {len} elements", seg.name))),
                }
            }
            _ => return Err(Error::Format(format!("{} has no properties of its own", seg.name))),
        }
    }
    Ok((cur, scope, false))
}

fn edit_props(pkg: &Package, props: &mut Vec<Property>, segs: &[Segment], op: ListOp) -> Result<()> {
    let seg = &segs[0];
    let pos = props
        .iter()
        .position(|p| pkg.fname_to_string(p.name).eq_ignore_ascii_case(&seg.name) && (seg.index.is_none() || p.kind == PropertyKind::Array || p.array_index as usize == seg.index.unwrap_or(0)))
        .ok_or_else(|| Error::Format(format!("no property {} (it has its class default)", seg.name)))?;
    let last = segs.len() == 1;
    if last {
        if let ListOp::RemoveProperty = op {
            props.remove(pos);
            return Ok(());
        }
        let Value::Array(items) = &mut props[pos].value else {
            return Err(Error::Format(format!("{} is not an array", seg.name)));
        };
        match op {
            ListOp::Add => {
                let v = items.last().cloned().ok_or_else(|| Error::Format("the array is empty: set element [0] first".into()))?;
                items.push(v);
            }
            ListOp::Duplicate(n) => {
                let v = items.get(n).cloned().ok_or_else(|| Error::Format(format!("no element {n}")))?;
                items.insert(n + 1, v);
            }
            ListOp::Remove(n) => {
                if n >= items.len() {
                    return Err(Error::Format(format!("no element {n}")));
                }
                items.remove(n);
            }
            ListOp::RemoveProperty => unreachable!(),
        }
        return Ok(());
    }
    match &mut props[pos].value {
        Value::Struct(StructValue::Tagged(ps)) => edit_props(pkg, ps, &segs[1..], op),
        Value::Array(items) => {
            let ix = seg.index.ok_or_else(|| Error::Format("give an element index".into()))?;
            match items.get_mut(ix) {
                Some(Value::Struct(StructValue::Tagged(ps))) => edit_props(pkg, ps, &segs[1..], op),
                _ => Err(Error::Format("element is not a struct".into())),
            }
        }
        _ => Err(Error::Format(format!("{} is not a struct or array", seg.name))),
    }
}

pub fn set_value(db: &ClassDb, pkg: &mut Package, obj: &mut Object, class: Option<ObjRef>, segs: &[Segment], text: &str) -> Result<()> {
    set_in_list(db, pkg, &mut obj.properties, class, segs, text)
}

/// Objects referencing export `i` (scanning every parsed export).
pub fn referrers(ed: &mut Editor, i: usize) -> Vec<usize> {
    let target = PackageIndex::export(i);
    let mut out = Vec::new();
    for j in 0..ed.pkg.exports.len() {
        if j == i {
            continue;
        }
        let e = &ed.pkg.exports[j];
        if [e.class, e.super_, e.outer, e.archetype].contains(&target) {
            out.push(j);
            continue;
        }
        if let Ok(Parsed::Object(o)) = ed.parsed(j) {
            if references(o).contains(&target) {
                out.push(j);
            }
        }
    }
    out
}

/// The shader maps a set of materials is drawn with: by base material
/// (every map compiled from it), by resource id and by static parameter set.
struct ShaderWants {
    bases: Vec<tempest_upk::io::Guid>,
    /// Each material's resources (one per quality level it has).
    materials: Vec<(String, Vec<tempest_upk::io::Guid>)>,
    ids: Vec<tempest_upk::io::Guid>,
    keys: Vec<crate::shadercache::MapKey>,
}

impl ShaderWants {
    fn of(ed: &mut Editor, exports: Vec<usize>) -> ShaderWants {
        let mut w = ShaderWants { bases: Vec::new(), materials: Vec::new(), ids: Vec::new(), keys: Vec::new() };
        let mut sets = Vec::new();
        for j in exports {
            let name = ed.pkg.object_name(PackageIndex::export(j));
            let Ok(Parsed::Object(o)) = ed.parsed(j) else { continue };
            match &o.native {
                crate::object::Native::Material(m) => {
                    w.bases.extend(m.resources.iter().map(|r| r.1.id));
                    w.materials.push((name, m.resources.iter().map(|r| r.1.id).collect()));
                }
                crate::object::Native::MaterialInstance(m) => {
                    for (_, r, set) in &m.permutations {
                        w.ids.push(r.id);
                        sets.push(set.clone());
                    }
                }
                _ => {}
            }
        }
        w.keys = sets.iter().map(|k| crate::shadercache::map_key(k, &ed.pkg)).collect();
        w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Undo then redo of operations that change payloads and append names
    /// and exports gives back the same bytes (a game package, when present).
    #[test]
    fn redo_puts_back_what_undo_took() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let path = Path::new(&home).join("Games/Tempest/8.1/ChaosGame/CookedPCConsole/DEVICE27309_LOBBY_ASSETS_SF.upk");
        if !path.exists() {
            eprintln!("skipped: no {}", path.display());
            return;
        }
        let db = ClassDb::new();
        let mut ed = Editor::open(&db, &path).unwrap();
        let original = ed.bytes();
        ed.begin_undo("rename");
        ed.rename(0, "redo_test_name").unwrap();
        ed.begin_undo("duplicate");
        ed.duplicate(0).unwrap();
        ed.end_undo();
        let edited = ed.bytes();
        assert_eq!(ed.undo().as_deref(), Some("duplicate"));
        assert_eq!(ed.undo().as_deref(), Some("rename"));
        assert_eq!(ed.bytes(), original);
        assert!(!ed.is_dirty());
        assert_eq!(ed.redo_labels(), vec!["rename".to_string(), "duplicate".to_string()]);
        assert_eq!(ed.redo().as_deref(), Some("rename"));
        assert_eq!(ed.redo().as_deref(), Some("duplicate"));
        assert_eq!(ed.bytes(), edited);
        assert_eq!(ed.redo(), None);
        // Undone again, then a new operation: nothing is left to redo.
        ed.undo();
        ed.begin_undo("rename again");
        ed.rename(0, "redo_test_other").unwrap();
        assert_eq!(ed.redo(), None);
        assert!(ed.redo_labels().is_empty());
    }

    #[test]
    fn parses_property_paths() {
        let p = parse_path("TextureParameterValues[3].ParameterValue").unwrap();
        assert_eq!(p, vec![Segment { name: "TextureParameterValues".into(), index: Some(3) }, Segment { name: "ParameterValue".into(), index: None }]);
        assert!(parse_path("a..b").is_err());
        assert!(parse_path("a[x]").is_err());
    }
}
