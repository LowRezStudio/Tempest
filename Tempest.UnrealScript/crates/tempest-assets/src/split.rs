//! A package delta taken apart into one delta per object, and put together
//! again: how a mod project keeps its edits ([`crate::project`]), so that two
//! people changing different objects of one package change different files.
//!
//! A part is an ordinary [`Delta`] with a single operation. Its image holds
//! that object only: its names and imports follow the object's content, and
//! references to the other objects of the delta are described by path like
//! any other (`refs`). The same edit therefore gives the same bytes whatever
//! else the package changes. Nothing is compressed: git does that, and the
//! bytes must not depend on a compressor's version.

use std::collections::HashMap;

use serde_json::{json, Value};
use tempest_unrealscript::objects::Layout;
use tempest_upk::io::{Error, FName, PackageIndex, Result};
use tempest_upk::{ObjectExport, Package, WriteOptions};

use crate::delta::{shared_summary, Compression, Delta, CACHE_NAMES, VERSION};
use crate::object::{none_name, parse_export, write_parsed};
use crate::reflect::ClassDb;
use crate::visit::{visit_parsed, Visitor};

fn layout_of(d: &Delta) -> Layout {
    Layout { editor_data: d.header["layout"]["editor_data"].as_bool().unwrap_or(true) }
}

/// Moves objects from one delta image into another.
struct Mover<'a> {
    from: &'a Package,
    /// `refs` of `from`: what each of its imports stands for.
    from_refs: &'a [Value],
    /// Exports of `from` that become exports of `to`.
    exports: HashMap<usize, usize>,
    /// Objects of `to` by lower-case path: what an import by path resolves to.
    by_path: &'a HashMap<String, usize>,
    to: &'a mut Package,
    refs: &'a mut Vec<Value>,
    names: HashMap<u32, u32>,
    memo: HashMap<PackageIndex, PackageIndex>,
}

impl Mover<'_> {
    fn reference(&mut self, idx: PackageIndex) -> PackageIndex {
        if idx.is_null() {
            return PackageIndex::NONE;
        }
        if let Some(&m) = self.memo.get(&idx) {
            return m;
        }
        let m = self.reference_new(idx);
        self.memo.insert(idx, m);
        m
    }

    fn reference_new(&mut self, idx: PackageIndex) -> PackageIndex {
        if let Some(k) = idx.export_index().and_then(|i| self.exports.get(&i)) {
            return PackageIndex::export(*k);
        }
        let desc = match idx.import_index() {
            Some(i) => self.from_refs.get(i).cloned().unwrap_or_else(|| json!({ "k": "import" })),
            None => json!({ "k": "export", "path": self.from_path(idx), "class": self.from.class_name_of(idx) }),
        };
        if desc["k"] == "export" {
            if let Some(&k) = desc["path"].as_str().and_then(|p| self.by_path.get(&p.to_ascii_lowercase())) {
                return PackageIndex::export(k);
            }
        }
        let outer = self.reference(self.from.object_outer(idx));
        let name = self.from.object_name(idx);
        let (class_package, class_name) = match idx.import_index() {
            Some(i) => (self.from.fname_to_string(self.from.imports[i].class_package), self.from.fname_to_string(self.from.imports[i].class_name)),
            None => {
                let e = &self.from.exports[idx.export_index().unwrap()];
                (if e.class.is_null() { "Core".to_string() } else { self.from.outermost_name(e.class) }, self.from.class_name_of(idx))
            }
        };
        let before = self.to.imports.len();
        let m = self.to.add_import(&class_package, &class_name, outer, &name);
        if self.to.imports.len() > before {
            self.refs.push(desc);
        }
        m
    }

    /// The object's path in the edited package (an export of the image whose
    /// outer is an import has that import's path in front, like the import itself).
    fn from_path(&self, idx: PackageIndex) -> String {
        self.from.object_path(idx)
    }

    /// Export `i` of `from`, with payload `data`, as export `k` of `to`.
    fn object(&mut self, db: &ClassDb, layout: Layout, i: usize, k: usize, data: &[u8], what: &str) -> Result<()> {
        let e = &self.from.exports[i];
        let table: Vec<PackageIndex> = [e.class, e.super_, e.outer, e.archetype].into_iter().map(|r| self.reference(r)).collect();
        {
            let me = &mut self.to.exports[k];
            me.class = table[0];
            me.super_ = table[1];
            me.outer = table[2];
            me.archetype = table[3];
        }
        let none = none_name(self.from);
        let mut p = parse_export(db, self.from, layout, i, data);
        crate::delta::ensure_decoded(&p, self.from, what)?;
        let problems = visit_parsed(&mut p, Some(none.index), self);
        if !problems.is_empty() {
            return Err(Error::Format(format!("{what}: {}", problems.join("; "))));
        }
        let to_none = none_name(self.to);
        let bytes = write_parsed(&p, layout, to_none);
        self.to.set_export_data(k, bytes);
        Ok(())
    }
}

impl Visitor for Mover<'_> {
    fn name(&mut self, n: &mut FName) {
        n.index = match self.names.get(&n.index) {
            Some(&m) => m,
            None => {
                let m = self.to.intern_name(self.from.name_str(n.index));
                self.names.insert(n.index, m);
                m
            }
        };
    }
    fn index(&mut self, i: &mut PackageIndex) {
        *i = self.reference(*i);
    }
}

fn empty_image(from: &Package) -> Package {
    let mut to = Package::default();
    to.summary = shared_summary(&from.summary);
    to.intern_name("None");
    to
}

/// The export entry of `e` without its references (they are moved later).
fn entry(e: &ObjectExport, name: FName) -> ObjectExport {
    ObjectExport { object_name: name, object_flags: e.object_flags, export_flags: e.export_flags, generation_net_object_count: e.generation_net_object_count.clone(), package_guid: e.package_guid, package_flags: e.package_flags, ..Default::default() }
}

fn header(of: &Delta, refs: Vec<Value>, ops: Vec<Value>) -> Value {
    let h = &of.header;
    // Fixed fields in a fixed order: the same edit is the same bytes.
    json!({
        "format": "tdelta",
        "version": VERSION,
        "kind": "upk",
        "target": h["target"],
        "package": h["package"],
        "layout": h["layout"],
        CACHE_NAMES: h[CACHE_NAMES] == json!(true),
        "refs": refs,
        "ops": ops,
    })
}

fn paths_of(d: &Delta) -> HashMap<String, usize> {
    d.ops().into_iter().filter_map(|o| Some((o.path.to_ascii_lowercase(), o.export?))).collect()
}

/// One delta per operation of `d`, which must hold its payloads itself
/// (created `fast` and without shared objects).
pub fn split(db: &ClassDb, d: &Delta) -> Result<Vec<Delta>> {
    if d.kind() != "upk" {
        return Err(Error::Format(format!("only package deltas are split (this one is {})", d.kind())));
    }
    if !d.from.is_empty() || !d.shared_hashes().is_empty() {
        return Err(Error::Format("this delta's payloads need the game's file or shared objects: it cannot be split".into()));
    }
    let image = if d.image.is_empty() { Package::default() } else { Package::parse(&d.image)? };
    let refs: Vec<Value> = d.header["refs"].as_array().cloned().unwrap_or_default();
    let ops: Vec<(Value, crate::delta::Op)> = d.header["ops"].as_array().cloned().unwrap_or_default().into_iter().zip(d.ops()).collect();
    let nothing = HashMap::new();
    let layout = layout_of(d);
    crate::delta::parallel_map(&ops, |(raw, op)| -> Result<Delta> {
        let mut raw = raw.clone();
        let mut to = empty_image(&image);
        let mut to_refs = Vec::new();
        if let Some(i) = op.export {
            let streamed = op.stream.and_then(|(s, o, n)| d.streams.get(s)?.get(o..o + n));
            let data = streamed.or(image.export_data.get(i).map(|v| v.as_slice())).unwrap_or(&[]);
            let name = to.intern_fname(&image.object_name(PackageIndex::export(i)));
            to.add_export(entry(&image.exports[i], name), Vec::new());
            let mut m = Mover { from: &image, from_refs: &refs, exports: HashMap::from([(i, 0)]), by_path: &nothing, to: &mut to, refs: &mut to_refs, names: HashMap::new(), memo: HashMap::new() };
            m.object(db, layout, i, 0, data, &op.path)?;
            raw["export"] = json!(0);
        }
        if let Some(o) = raw.as_object_mut() {
            o.shift_remove("stream");
        }
        let image = if op.export.is_some() { to.to_bytes(&WriteOptions { compress: false, obscure: false }) } else { Vec::new() };
        Ok(Delta { header: header(d, to_refs, vec![raw]), image, ..Default::default() })
    })
    .into_iter()
    .collect()
}

/// The parts of one package as a single delta, whatever order they come in.
pub fn join(db: &ClassDb, parts: &[Delta]) -> Result<Delta> {
    let first = parts.first().ok_or_else(|| Error::Format("no edits to join".into()))?;
    let mut parts: Vec<(&Delta, Value, crate::delta::Op)> = parts
        .iter()
        .flat_map(|d| d.header["ops"].as_array().cloned().unwrap_or_default().into_iter().zip(d.ops()).map(move |(raw, op)| (d, raw, op)))
        .collect();
    if let Some((d, ..)) = parts.iter().find(|(d, ..)| d.header["layout"] != first.header["layout"] || !d.target().eq_ignore_ascii_case(first.target())) {
        return Err(Error::Format(format!("{} and {} are not edits of the same package", first.target(), d.target())));
    }
    // Outers before their children, deletes last, as `delta::create` lists them.
    parts.sort_by(|(_, _, a), (_, _, b)| (a.op == "delete", a.path.matches('.').count(), &a.path).cmp(&(b.op == "delete", b.path.matches('.').count(), &b.path)));
    let images: Vec<Option<Package>> = parts.iter().map(|(d, _, op)| op.export.map(|_| Package::parse(&d.image)).transpose()).collect::<Result<_>>()?;
    let layout = layout_of(first);
    let mut to = match images.iter().flatten().next() {
        Some(p) => empty_image(p),
        None => Package::default(),
    };
    to.intern_name("None");
    // Every object has its place before the payloads refer to them.
    let mut by_path: HashMap<String, usize> = HashMap::new();
    let mut exports: Vec<Option<usize>> = Vec::new();
    for ((_, _, op), image) in parts.iter().zip(&images) {
        let (Some(image), Some(i)) = (image, op.export) else {
            exports.push(None);
            continue;
        };
        let e = image.exports.get(i).ok_or_else(|| Error::Format(format!("{}: its object is missing", op.path)))?;
        let name = to.intern_fname(&image.object_name(PackageIndex::export(i)));
        to.add_export(entry(e, name), Vec::new());
        let k = to.exports.len() - 1;
        if by_path.insert(op.path.to_ascii_lowercase(), k).is_some() {
            return Err(Error::Format(format!("{} is edited twice", op.path)));
        }
        exports.push(Some(k));
    }
    let mut refs = Vec::new();
    let mut ops = Vec::new();
    for (((d, raw, op), image), k) in parts.iter().zip(&images).zip(&exports) {
        let mut raw = raw.clone();
        if let (Some(image), Some(i), Some(k)) = (image, op.export, *k) {
            let from_refs: Vec<Value> = d.header["refs"].as_array().cloned().unwrap_or_default();
            let data = image.export_data.get(i).map(|v| v.as_slice()).unwrap_or(&[]);
            let mut m = Mover { from: image, from_refs: &from_refs, exports: HashMap::from([(i, k)]), by_path: &by_path, to: &mut to, refs: &mut refs, names: HashMap::new(), memo: HashMap::new() };
            m.object(db, layout, i, k, data, &op.path)?;
            raw["export"] = json!(k);
        }
        ops.push(raw);
    }
    debug_assert_eq!(paths_of(&Delta { header: json!({ "ops": ops }), ..Default::default() }).len(), by_path.len());
    let image = to.to_bytes(&WriteOptions { compress: false, obscure: false });
    Ok(Delta { header: header(first, refs, ops), image, ..Default::default() })
}

/// A part's file: like [`Delta::to_bytes`], never compressed.
pub fn part_bytes(d: &Delta) -> Vec<u8> {
    let mut d = d.clone();
    d.compression = Compression::None;
    d.to_bytes()
}
