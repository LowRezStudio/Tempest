//! `project.diff`: what changed between two versions of a project's files, to
//! read ([`crate::readable`]). An edit alone says what it does to the game's
//! file, so each version is put into the game's own object or row first, and
//! "no edit" is the game's version.

use super::project_calls::{describe, label, slot_of, Slot};
use super::*;
use crate::delta::{self, Delta};
use crate::project::{self, is_inside, under, Target};
use crate::readable::{compare, size, Change, Changes, Tree};

/// Bigger pictures and texts of shipped files are only named.
const SHOWN_FILE: usize = 8 << 20;
/// Longest side of the pictures sent.
const PICTURE: u32 = 512;

/// The game's own files, read once for a whole call.
#[derive(Default)]
struct Originals {
    /// The last one: they are big, and the files of one come together.
    package: Option<(String, Option<Package>)>,
    /// Rows by document, table and key; `/header` for a document's fields.
    rows: HashMap<(String, String, String), J>,
}

/// One version, as it is in the game with the edit.
#[derive(Default)]
struct Version {
    tree: Option<Tree>,
    picture: Option<Vec<u8>>,
    /// The object's place in its package.
    index: Option<usize>,
}

/// (document, table, key) of a row's file.
fn row_place(path: &str, versions: [Option<&[u8]>; 3]) -> Option<(String, String, String)> {
    let Some(Slot::Table(doc)) = slot_of(path) else { return None };
    let v = versions.into_iter().flatten().find_map(|b| project::parse(b).ok())?;
    if v["header"].is_object() {
        return Some((doc, "/header".into(), String::new()));
    }
    Some((doc, v["table"].as_str()?.into(), v["key"].as_str()?.into()))
}

/// What happened to the thing itself: the first edit of something the game
/// has adds a file and changes the thing.
fn changed(path: &str, was: Option<&[u8]>, now: Option<&[u8]>) -> &'static str {
    let edit = project::target_of(path).is_some();
    // Whether it is there with this version of the edit; `None`: as in the game.
    let there = |b: Option<&[u8]>| -> Option<bool> {
        let Some(b) = b else { return (!edit).then_some(false) };
        let op = match path.ends_with(".tdelta") {
            true => Delta::from_bytes(b).ok().and_then(|d| d.ops().first().map(|o| o.op.clone())),
            false if edit => project::parse(b).ok().and_then(|v| v["op"].as_str().map(str::to_string)),
            false => None,
        };
        Some(op.as_deref() != Some("delete"))
    };
    let adds = |b: Option<&[u8]>| b.is_some_and(|b| if path.ends_with(".tdelta") { Delta::from_bytes(b).is_ok_and(|d| d.ops().first().is_some_and(|o| o.op == "add")) } else { edit && project::parse(b).is_ok_and(|v| v["op"] == "add") });
    let game = !(adds(was) || adds(now));
    match (there(was).unwrap_or(game), there(now).unwrap_or(game)) {
        (false, true) => "added",
        (true, false) => "removed",
        _ => "changed",
    }
}

fn is_picture(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG") || b.starts_with(b"\xff\xd8\xff")
}

impl Server {
    /// The game's rows of these places, each document read once.
    fn original_rows(&mut self, places: &[(String, String, String)], out: &mut Originals) -> Res<()> {
        let mut docs: Vec<&String> = places.iter().map(|p| &p.0).collect();
        docs.sort();
        docs.dedup();
        for doc in docs {
            if self.mcts.is_none() {
                self.mcts_open(&json!({}))?;
            }
            let ws = self.mcts()?;
            let Ok(d) = ws.doc(doc) else { continue };
            // Not edited: it is what is open.
            let read;
            let m = if d.dirty {
                read = mcts::parse_obscured(&std::fs::read(&d.path)?, &ws.tokens)?;
                &read
            } else {
                &d.marshal
            };
            let mut tables: HashMap<&str, Vec<&str>> = HashMap::new();
            for p in places.iter().filter(|p| p.0 == *doc) {
                tables.entry(&p.1).or_default().push(&p.2);
            }
            for (table, keys) in tables {
                if table == "/header" {
                    out.rows.insert((doc.clone(), table.into(), String::new()), J::Object(mcts::delta::header_fields(&ws.tokens, m)));
                    continue;
                }
                for (k, row) in mcts::delta::rows_json(&ws.tokens, m, table, &keys) {
                    out.rows.insert((doc.clone(), table.into(), k), row);
                }
            }
        }
        Ok(())
    }

    fn original_package<'a>(&self, rel: &str, of: &'a mut Originals) -> Option<&'a Package> {
        if of.package.as_ref().is_none_or(|(r, _)| r != rel) {
            let root = self.dir().map(crate::twrk::game_root).ok()?;
            let pkg = is_inside(rel).then(|| PackageFile::open(under(&root, rel)).and_then(|f| f.load()).ok()).flatten();
            of.package = Some((rel.to_string(), pkg));
        }
        of.package.as_ref()?.1.as_ref()
    }

    /// Object `path` of `pkg`, with its picture when it is a texture.
    fn object_version(&self, pkg: &Package, name: &str, path: &str, pictures: bool) -> Version {
        let Ok(db) = self.db() else { return Version::default() };
        let Some(i) = (0..pkg.exports.len()).find(|&i| pkg.object_path(PackageIndex::export(i)).eq_ignore_ascii_case(path)) else { return Version::default() };
        let data = pkg.export_data.get(i).map(|d| d.as_slice()).unwrap_or(&[]);
        match parse_export(db, pkg, package_layout(pkg), i, data) {
            Parsed::Object(o) => {
                let picture = match (&self.src, &o.native) {
                    (Some(src), Native::Texture2D(_)) if pictures => texture_ops::export_png_preview(db, pkg, name, src, i, &o, PICTURE).ok(),
                    _ => None,
                };
                Version { tree: Some(Tree::of_object(pkg, &o)), picture, index: Some(i) }
            }
            _ => Version { tree: Some(Tree::Bytes(data.len(), project::hash(data))), picture: None, index: Some(i) },
        }
    }

    /// `bytes`: the file (`None`: there is none, so the game's version).
    fn version_of(&self, path: &str, bytes: Option<&[u8]>, object: &str, place: Option<&(String, String, String)>, of: &mut Originals, pictures: bool) -> Res<Version> {
        let tree = |t: Tree| Ok(Version { tree: Some(t), picture: None, index: None });
        let Some(target) = project::target_of(path) else {
            // Shipped files, the details, the readme.
            let Some(b) = bytes else { return Ok(Version::default()) };
            if path == project::FILE {
                let mut v = project::parse(b)?;
                for k in ["format", "originals"] {
                    v.as_object_mut().map(|o| o.shift_remove(k));
                }
                return tree(Tree::of_json(&v));
            }
            if b.len() <= SHOWN_FILE {
                if is_picture(b) {
                    return Ok(Version { tree: Some(Tree::Bytes(b.len(), project::hash(b))), picture: pictures.then(|| b.to_vec()), index: None });
                }
                if let Some(t) = std::str::from_utf8(b).ok().filter(|t| !t.contains('\0')) {
                    return tree(Tree::Text(t.to_string()));
                }
            }
            return tree(Tree::Bytes(b.len(), project::hash(b)));
        };
        match target {
            Target::Table(_) => {
                let Some(place) = place else { return Ok(Version::default()) };
                let row = match bytes.map(project::parse).transpose()? {
                    Some(v) if v["op"] == "delete" => None,
                    Some(v) if v["header"].is_object() => Some(v["header"].clone()),
                    Some(v) => Some(v["row"].clone()),
                    None => of.rows.get(place).cloned(),
                };
                Ok(Version { tree: row.as_ref().map(Tree::of_json), picture: None, index: None })
            }
            Target::Package(rel) => {
                let db = self.db()?;
                let part = bytes.map(Delta::from_bytes).transpose()?;
                let name = rel.rsplit('/').next().unwrap_or(&rel).trim_end_matches(".upk").to_string();
                let Some(original) = self.original_package(&rel, of) else { return Err(format!("{} is not in this game folder", label(&Slot::Game(rel))).into()) };
                match part {
                    None => Ok(self.object_version(original, &name, object, pictures)),
                    Some(d) => {
                        let mut ed = Editor::from_package(db, name.clone(), original.clone());
                        delta::apply(db, &mut ed, &d, delta::Phase::All)?;
                        Ok(self.object_version(&ed.pkg, &name, object, pictures))
                    }
                }
            }
            _ => match bytes {
                Some(b) => tree(Tree::Bytes(b.len(), project::hash(b))),
                None => Ok(Version::default()),
            },
        }
    }

    /// Two packages kept whole: the objects that differ.
    fn whole_changes(&self, path: &str, was: Option<&[u8]>, now: Option<&[u8]>, of: &mut Originals) -> Option<Changes> {
        let db = self.db().ok()?;
        let read = |b: Option<&[u8]>, of: &mut Originals| match (b, slot_of(path)) {
            (Some(b), _) => Package::parse(b).ok(),
            (None, Some(Slot::Game(rel))) => self.original_package(&rel, of).cloned(),
            _ => None,
        };
        let (a, b) = (read(was, of)?, read(now, of)?);
        let mut out = Changes::default();
        let all = delta::compare(db, &a, &b);
        out.more = all.len().saturating_sub(crate::readable::FIELDS);
        out.fields = all.into_iter().take(crate::readable::FIELDS).map(|d| Change { at: d, was: None, now: None }).collect();
        Some(out)
    }

    /// The object a `.tdelta` changes, from whichever version says it.
    fn object_of(path: &str, versions: [Option<&[u8]>; 3]) -> String {
        if !path.ends_with(".tdelta") {
            return String::new();
        }
        versions.into_iter().flatten().find_map(|b| Delta::from_bytes(b).ok()?.ops().into_iter().next().map(|o| o.path)).unwrap_or_default()
    }

    /// A row by the name it has in game, when it has one.
    fn name_row(&mut self, r: &mut J, versions: [Option<&[u8]>; 3]) {
        if r["kind"] != "row" {
            return;
        }
        let Some(row) = versions.into_iter().flatten().find_map(|b| project::parse(b).ok().map(|v| v["row"].clone()).filter(J::is_object)) else { return };
        // A message's own text is its name.
        if let Some(t) = row["MESSAGE"].as_str().filter(|t| !t.is_empty()) {
            r["detail"] = json!(t.chars().take(80).collect::<String>());
            return;
        }
        let Some(id) = row["NAME_MSG_ID"].as_u64().filter(|n| *n > 0) else { return };
        let Some(ws) = self.mcts.as_mut() else { return };
        let Ok(texts) = ws.messages(&json!({ "ids": [id], "langs": ["INT"] })) else { return };
        if let Some(t) = texts[id.to_string()]["INT"]["text"].as_str().filter(|t| !t.is_empty()) {
            r["detail"] = json!(t.chars().take(80).collect::<String>());
        }
    }

    /// What a message id of a row says, beside the number.
    fn with_messages(&mut self, fields: &mut [Change]) {
        let id = |c: &Change, v: &Option<String>| v.as_ref().filter(|_| c.at.ends_with("_MSG_ID")).and_then(|v| v.parse::<u64>().ok()).filter(|n| *n > 0);
        let ids: Vec<u64> = fields.iter().flat_map(|c| [id(c, &c.was), id(c, &c.now)]).flatten().collect();
        let Some(ws) = self.mcts.as_mut().filter(|_| !ids.is_empty()) else { return };
        let Ok(texts) = ws.messages(&json!({ "ids": ids, "langs": ["INT"] })) else { return };
        for c in fields.iter_mut() {
            let (was, now) = (id(c, &c.was), id(c, &c.now));
            for (n, v) in [(was, &mut c.was), (now, &mut c.now)] {
                if let (Some(n), Some(v)) = (n, v) {
                    if let Some(t) = texts[n.to_string()]["INT"]["text"].as_str().filter(|t| !t.is_empty()) {
                        *v = format!("{n} “{}”", t.chars().take(80).collect::<String>());
                    }
                }
            }
        }
    }

    /// `project.diff {files: [{path, was, now}], brief?, pictures?}`: `was` and
    /// `now` are paths of the two versions (or `null`). `{files: [{path, name,
    /// detail, file, kind, change, fields: [{at, was, now}], lines: [[-|+, text]],
    /// more, pictures: {was, now}, note, open}]}`; with `brief` only what it is.
    pub(super) fn project_diff(&mut self, p: &J) -> Res<J> {
        let brief = opt_b(p, "brief").unwrap_or(false);
        let pictures = opt_b(p, "pictures").unwrap_or(true);
        type File = (String, Option<Vec<u8>>, Option<Vec<u8>>);
        let mut files: Vec<File> = Vec::new();
        for f in p["files"].as_array().into_iter().flatten() {
            let path = s(f, "path")?.to_string();
            let read = |k: &str| -> Res<Option<Vec<u8>>> { Ok(f[k].as_str().map(std::fs::read).transpose()?.map(|b| project::unpack(&path, b)).transpose()?) };
            let (was, now) = (read("was")?, read("now")?);
            files.push((path, was, now));
        }
        let mut of = Originals::default();
        let places: Vec<Option<(String, String, String)>> = files.iter().map(|(p, w, n)| row_place(p, [n.as_deref(), w.as_deref(), None])).collect();
        if !brief {
            // Without the game's rows a new edit shows as a new row.
            let _ = self.original_rows(&places.iter().flatten().cloned().collect::<Vec<_>>(), &mut of);
        }
        let mut out = Vec::new();
        for ((path, was, now), place) in files.iter().zip(&places) {
            let (was, now) = (was.as_deref(), now.as_deref());
            let mut r = describe(path, now.or(was), None);
            if let Some(o) = r.as_object_mut() {
                o.shift_remove("mine");
                o.shift_remove("theirs");
            }
            self.name_row(&mut r, [now, was, None]);
            r["change"] = json!(changed(path, was, now));
            // Where it is edited.
            r["open"] = match (slot_of(path), place) {
                (Some(Slot::Table(doc)), place) => json!({ "doc": doc, "table": place.as_ref().map(|p| &p.1).filter(|t| *t != "/header"), "key": place.as_ref().map(|p| &p.2) }),
                (Some(slot), _) => self.project_path(&slot).map(|p| json!({ "path": p.to_string_lossy() })).unwrap_or(J::Null),
                _ => J::Null,
            };
            if brief {
                out.push(r);
                continue;
            }
            let object = Self::object_of(path, [now, was, None]);
            let changes = if matches!(project::target_of(path), Some(Target::WholeGame(_) | Target::WholeProject(_) | Target::WholeOutside(_))) {
                self.whole_changes(path, was, now, &mut of).ok_or_else(|| "a whole file, which cannot be compared here".into())
            } else {
                let a = self.version_of(path, was, &object, place.as_ref(), &mut of, pictures);
                let b = self.version_of(path, now, &object, place.as_ref(), &mut of, pictures);
                match (a, b) {
                    (Ok(a), Ok(b)) => {
                        let c = compare(a.tree.as_ref(), b.tree.as_ref());
                        if let (Some(i), true) = (b.index.or(a.index), r["open"].is_object()) {
                            r["open"]["export"] = json!(i);
                        }
                        for (k, v) in [("was", a.picture), ("now", b.picture)] {
                            if let Some(png) = v {
                                r["pictures"][k] = self.bins.add(png);
                            }
                        }
                        Ok(c)
                    }
                    (Err(e), _) | (_, Err(e)) => Err(e),
                }
            };
            match changes {
                Ok(mut c) => {
                    self.with_messages(&mut c.fields);
                    if c.is_empty() && r.get("pictures").is_none() && was != now {
                        r["note"] = json!(match (was, now) {
                            (None, Some(b)) => format!("A new file, {}", size(b.len())),
                            (Some(b), None) => format!("The file was {}", size(b.len())),
                            _ => "Its content changed, but not in a way that can be shown here.".into(),
                        });
                    }
                    if let (Some(o), J::Object(c)) = (r.as_object_mut(), c.json()) {
                        o.extend(c);
                    }
                }
                Err(e) => r["note"] = json!(format!("What changed cannot be shown: {e}")),
            }
            out.push(r);
        }
        Ok(json!({ "files": out }))
    }

    /// For a conflict that is answered as a whole: every field one side
    /// changed, with all three values (`sides`), and the pictures.
    pub(super) fn project_sides(&mut self, c: &mut J, base: Option<&[u8]>, mine: Option<&[u8]>, theirs: Option<&[u8]>) {
        let path = c["path"].as_str().unwrap_or_default().to_string();
        self.name_row(c, [mine, theirs, base]);
        let place = row_place(&path, [mine, theirs, base]);
        let mut of = Originals::default();
        let _ = self.original_rows(&place.iter().cloned().collect::<Vec<_>>(), &mut of);
        if let Some(clashes) = c["clashes"].as_array_mut().filter(|c| !c.is_empty()) {
            // Neither had an edit of it: it was what the game has.
            if let Some(row) = place.as_ref().filter(|_| base.is_none()).and_then(|p| of.rows.get(p)) {
                for k in clashes {
                    let v = k["at"].as_str().and_then(|at| at.strip_prefix("/row")).and_then(|at| row.pointer(at)).cloned();
                    k["base"] = v.unwrap_or(J::Null);
                }
            }
            return;
        }
        let object = Self::object_of(&path, [mine, theirs, base]);
        let mut read = |b: Option<&[u8]>| self.version_of(&path, b, &object, place.as_ref(), &mut of, true);
        let (Ok(b), Ok(m), Ok(t)) = (read(base), read(mine), read(theirs)) else { return };
        let (dm, dt) = (compare(b.tree.as_ref(), m.tree.as_ref()), compare(b.tree.as_ref(), t.tree.as_ref()));
        let mut sides: Vec<J> = Vec::new();
        for f in &dm.fields {
            let other = dt.fields.iter().find(|o| o.at == f.at);
            sides.push(json!({ "at": f.at, "base": f.was, "mine": f.now, "theirs": other.map_or(&f.was, |o| &o.now), "both": other.is_some_and(|o| o.now != f.now) }));
        }
        for f in dt.fields.iter().filter(|f| !dm.fields.iter().any(|o| o.at == f.at)) {
            sides.push(json!({ "at": f.at, "base": f.was, "mine": f.was, "theirs": f.now, "both": false }));
        }
        // What they disagree about first.
        sides.sort_by_key(|s| s["both"] != true);
        c["sides"] = J::Array(sides);
        for (k, v) in [("base", b.picture), ("mine", m.picture), ("theirs", t.picture)] {
            if let Some(png) = v {
                c["pictures"][k] = self.bins.add(png);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_edit_of_a_row_changes_it() {
        let row = |op: &str| json!({ "table": "T", "key": "1", "op": op, "row": {} }).to_string().into_bytes();
        let (set, add, delete) = (row("set"), row("add"), row("delete"));
        let of = |a: Option<&Vec<u8>>, b: Option<&Vec<u8>>| changed("edits/tables/assembly/T/1.json", a.map(|v| v.as_slice()), b.map(|v| v.as_slice()));
        assert_eq!([of(None, Some(&set)), of(Some(&set), None), of(Some(&set), Some(&set))], ["changed"; 3]);
        assert_eq!([of(None, Some(&add)), of(Some(&add), None), of(Some(&add), Some(&add))], ["added", "removed", "changed"]);
        assert_eq!([of(None, Some(&delete)), of(Some(&delete), None), of(Some(&set), Some(&delete))], ["removed", "added", "removed"]);
        let file = |a: Option<&[u8]>, b: Option<&[u8]>| changed("mod-files/a.lua", a, b);
        assert_eq!([file(None, Some(b"x")), file(Some(b"x"), None), file(Some(b"x"), Some(b"y"))], ["added", "removed", "changed"]);
    }
}
