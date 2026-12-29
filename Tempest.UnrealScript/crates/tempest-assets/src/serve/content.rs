//! New content that is more than rows of the assembly: the picture of an
//! item, copied into every package that holds the one it is modelled on, and
//! the file of a map. The rows are `mcts/create.rs` and `mcts/content.rs`.
//!
//! What the packages look like (8.1): an icon is a `Texture2D` in one or more
//! screen packages (`GlobalUI_SF`, `SPRAY_TYPE_UI_SF`, …); an avatar, loading
//! frame or death card is a small `SwfMovie` in `GameUI_SF` and `LobbyUI_SF`
//! that draws external images, textures next to it named like the image
//! files. Each package has `ObjectReferencer`s listing all of them: nothing
//! else keeps an object the game finds by name loaded.

use super::*;
use crate::mcts::content::{map_file, resource_object, words};
use crate::swf::{parse_external_image, set_exporter_name, set_external_image_file, ExternalImage, Movie, Tag};
use crate::value::Value;

/// The packages that hold every movie picture: a match and the lobby.
const MOVIE_PACKAGES: [&str; 2] = ["GameUI_SF", "LobbyUI_SF"];

/// A picture added to the packages.
struct Picture {
    /// As resources name it: `Group.Texture` or `..\Group\Movie.swf`.
    resource: String,
    /// The files of the packages holding it.
    packages: Vec<String>,
    warnings: Vec<String>,
}

/// The external image a tag defines.
fn external_image(t: &Tag) -> Option<ExternalImage> {
    matches!(t.code, 1001 | 1009).then(|| parse_external_image(t.code, &t.data)).flatten()
}

/// The picture of a movie: the one image that fills most of it, when it has
/// one frame, no scripts and only one such image. The index of its tag.
fn main_image(m: &Movie) -> Option<(usize, ExternalImage)> {
    let (x0, x1, y0, y1) = m.frame();
    let stage = ((x1 - x0) * (y1 - y0)).abs();
    let scripted = crate::swf::info(m)["scripts"].as_array().is_some_and(|s| !s.is_empty());
    if m.frame_count() != 1 || scripted {
        return None;
    }
    let mut large = m.tags.iter().enumerate().filter_map(|(i, t)| Some((i, external_image(t)?))).filter(|(_, img)| img.width as f32 * img.height as f32 * 2.0 >= stage);
    let first = large.next()?;
    large.next().is_none().then_some(first)
}

/// The name of the texture an external image is loaded from.
fn image_object(img: &ExternalImage) -> &str {
    let file = img.file_name.rsplit(['/', '\\']).next().unwrap_or(&img.file_name);
    file.rsplit_once('.').map(|(n, _)| n).unwrap_or(file)
}

/// The pixels of `file` at `width`×`height`, scaled when it has another
/// size. One of another shape is stretched, or with `bars` gets black bars.
fn picture_source(file: &Path, width: u32, height: u32, bars: bool, warnings: &mut Vec<String>) -> Res<ImportSource> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (mut w, mut h, mut rgba) = if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("dds")) {
        let d = crate::dds::read_dds(&bytes)?;
        if (d.width, d.height) == (width, height) {
            return Ok(ImportSource::Encoded { format: d.format, width: d.width, height: d.height, mips: d.mips });
        }
        if !bars {
            return Err(format!("the picture is {}×{}: use a DDS of {width}×{height}, or a PNG of any size", d.width, d.height).into());
        }
        let mip = d.mips.first().ok_or("the picture is empty")?;
        (d.width, d.height, crate::dds::decode_rgba(d.format, d.width, d.height, mip)?)
    } else {
        crate::dds::read_png(&bytes)?
    };
    if (w, h) == (width, height) {
        return Ok(ImportSource::Rgba { width, height, rgba });
    }
    let (have, want) = (w as f32 / h as f32, width as f32 / height as f32);
    if bars {
        (w, h, rgba) = with_bars(w, h, &rgba, want);
    } else if (have / want - 1.0).abs() > 0.02 {
        warnings.push(format!("The picture is {w}×{h} and is stretched to the {width}×{height} the game shows it at."));
    }
    // Halved first: scaling far down in one go would skip pixels.
    while w >= width * 2 && h >= height * 2 {
        (w, h, rgba) = crate::dds::downsample_rgba(w, h, &rgba);
    }
    Ok(ImportSource::Rgba { width, height, rgba: crate::dds::resize_rgba(w, h, &rgba, width, height) })
}

/// A whole picture between black bars, in the shape `want` (width over
/// height): what the game's loading screen thumbnails look like.
fn with_bars(w: u32, h: u32, rgba: &[u8], want: f32) -> (u32, u32, Vec<u8>) {
    let bw = ((h as f32 * want).round() as u32).max(w);
    let bh = ((w as f32 / want).round() as u32).max(h);
    let (x, y) = ((bw - w) / 2, (bh - h) / 2);
    let mut out: Vec<u8> = [0, 0, 0, 255].repeat((bw * bh) as usize);
    for r in 0..h {
        let (from, to) = ((r * w * 4) as usize, (((y + r) * bw + x) * 4) as usize);
        let n = (w * 4) as usize;
        out[to..to + n].copy_from_slice(&rgba[from..from + n]);
    }
    (bw, bh, out)
}

/// The size of a texture.
fn texture_size(ed: &mut Editor, i: usize) -> Res<(u32, u32)> {
    match &ed.object(i)?.native {
        Native::Texture2D(t) => t.mips.first().map(|m| (m.size_x as u32, m.size_y as u32)).ok_or_else(|| "the texture is empty".into()),
        _ => Err("the picture to copy is not a texture".into()),
    }
}

/// The export of `ed` at an object path, ignoring case.
fn at_path(ed: &Editor, path: &str) -> Option<usize> {
    let leaf = path.rsplit('.').next().unwrap_or(path);
    (0..ed.pkg.exports.len()).find(|&i| {
        let at = PackageIndex::export(i);
        ed.pkg.object_name(at).eq_ignore_ascii_case(leaf) && ed.pkg.object_path(at).eq_ignore_ascii_case(path)
    })
}

/// The mips of texture `i` that are in a texture cache, not in the package.
fn cached_mips(ed: &mut Editor, i: usize) -> Vec<(usize, crate::texture::Mip)> {
    if !ed.pkg.class_name_of(PackageIndex::export(i)).to_ascii_lowercase().ends_with("texture2d") {
        return Vec::new();
    }
    match ed.object(i).map(|o| &o.native) {
        Ok(Native::Texture2D(t)) => t.mips.iter().enumerate().filter(|(_, m)| !m.data.is_unused() && m.data.inline.is_none()).map(|(mi, m)| (mi, m.clone())).collect(),
        _ => Vec::new(),
    }
}

/// List `new` in every `ObjectReferencer` that lists `like`.
fn keep_loaded(ed: &mut Editor, like: usize, new: usize) -> Res<()> {
    let (like, new) = (PackageIndex::export(like), PackageIndex::export(new));
    for i in 0..ed.pkg.exports.len() {
        if !ed.pkg.class_name_of(PackageIndex::export(i)).eq_ignore_ascii_case("ObjectReferencer") {
            continue;
        }
        let mut o = ed.object(i)?.clone();
        let mut listed = false;
        for p in o.properties.iter_mut() {
            if let Value::Array(items) = &mut p.value {
                if items.iter().any(|v| matches!(v, Value::Object(x) if *x == like)) {
                    items.push(Value::Object(new));
                    listed = true;
                }
            }
        }
        if listed {
            ed.replace_object(i, o)?;
            ed.mark_dirty(i);
        }
    }
    Ok(())
}

/// A copy of texture `like` called `name` showing `source`.
fn copy_texture(db: &ClassDb, ed: &mut Editor, like: usize, name: &str, source: ImportSource) -> Res<usize> {
    let t = ed.duplicate(like)?;
    ed.rename(t, name)?;
    let mut o = ed.object(t)?.clone();
    o.net_index = -1;
    let opts = ImportOptions { mips: None, format: None, keep_alpha: true, pad_blocks: true };
    texture_ops::import(db, &mut ed.pkg, t, &mut o, source, &opts)?;
    ed.replace_object(t, o)?;
    ed.mark_dirty(t);
    keep_loaded(ed, like, t)?;
    Ok(t)
}

/// The texture called `name` next to movie `like`.
fn beside(ed: &Editor, like: usize, name: &str) -> Res<usize> {
    let outer = ed.pkg.exports[like].outer;
    (0..ed.pkg.exports.len())
        .find(|&i| ed.pkg.exports[i].outer == outer && ed.pkg.object_name(PackageIndex::export(i)).eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("the texture {name} is not in the package of its movie").into())
}

/// A copy of movie `like` called `name` whose main image is `file`.
fn copy_movie(db: &ClassDb, ed: &mut Editor, like: usize, name: &str, file: &Path, bars: bool, warnings: &mut Vec<String>) -> Res<()> {
    let mut m = Movie::parse(&ed.with_object(like, media::swf_export)??)?;
    let (tag, img) = main_image(&m).ok_or("the movie to copy draws no single picture")?;
    let texture = beside(ed, like, image_object(&img))?;
    let source = picture_source(file, img.width as u32, img.height as u32, bars, warnings)?;
    let image = format!("{name}_I1");
    let new_texture = copy_texture(db, ed, texture, &image, source)?;

    let extension = img.file_name.rfind('.').map(|i| &img.file_name[i..]).unwrap_or(".tga");
    let t = &mut m.tags[tag];
    t.data = set_external_image_file(t.code, &t.data, &format!("{image}{extension}")).ok_or("the movie's image tag cannot be read")?;
    if let Some(t) = m.tags.iter_mut().find(|t| t.code == 1000) {
        if let Some(data) = set_exporter_name(&t.data, name) {
            t.data = data;
        }
    }
    let i = ed.duplicate(like)?;
    ed.rename(i, name)?;
    let mut o = ed.object(i)?.clone();
    o.net_index = -1;
    media::swf_import(&mut ed.pkg, &mut o, &m.write())?;
    let (from, to) = (PackageIndex::export(texture), PackageIndex::export(new_texture));
    let mut linked = false;
    for p in o.properties.iter_mut() {
        if let Value::Array(items) = &mut p.value {
            for v in items.iter_mut() {
                if matches!(v, Value::Object(x) if *x == from) {
                    *v = Value::Object(to);
                    linked = true;
                }
            }
        }
    }
    if !linked {
        return Err("the movie to copy does not refer to its picture".into());
    }
    ed.replace_object(i, o)?;
    ed.mark_dirty(i);
    keep_loaded(ed, like, i)
}

impl Server {
    /// `mcts.create`: the rows (`Workspace::create`), and for an item, ability
    /// or card with a `picture` (a PNG or DDS file) that picture in the
    /// packages; for a map its file (see [`Self::create_map`]).
    pub(super) fn mcts_create(&mut self, p: &J) -> Res<J> {
        if opt_s(p, "kind").as_deref() == Some("map") {
            return self.create_map(p);
        }
        let Some(file) = opt_s(p, "picture").filter(|f| !f.is_empty()) else {
            return Ok(self.mcts_mut()?.create(p)?);
        };
        let template = p.get("template").and_then(|v| v.as_u64()).ok_or("missing template id")?;
        let (_, resource) = self.mcts()?.icon_of(template)?.ok_or("what this is made from has no picture to replace: pick another template")?;
        let name = opt_s(p, "name").unwrap_or_default();
        // A loading screen: the picture is the screen, its icon a thumbnail of it.
        let Some((_, screen)) = self.mcts()?.screen_of(template)? else {
            let picture = self.add_picture(&resource, None, &name, Path::new(&file), false)?;
            return self.create_with(p, picture);
        };
        let large = self.add_picture(&screen, Some("Screen"), &name, Path::new(&file), false)?;
        let mut picture = match self.add_picture(&resource, None, &name, Path::new(&file), true) {
            Ok(p) => p,
            Err(e) => {
                self.undo_in(&large.packages);
                return Err(e);
            }
        };
        // Both lists whole: undoing takes one step back per entry.
        picture.packages.extend(large.packages);
        picture.warnings.extend(large.warnings);
        let mut q = p.clone();
        q["screenResource"] = json!(large.resource);
        self.create_with(&q, picture)
    }

    /// `mcts.picture {template}` or `{map: true}`: the picture a new one made
    /// from this takes the place of: `{resource, width, height, path, index}`,
    /// the last two the texture to show; `null` when there is none.
    pub(super) fn mcts_picture(&mut self, p: &J) -> Res<J> {
        let like = match p.get("template").and_then(|v| v.as_u64()) {
            Some(template) => match self.mcts()?.screen_of(template)? {
                Some(screen) => Some(screen),
                None => self.mcts()?.icon_of(template)?,
            },
            None => self.mcts()?.map_picture()?,
        };
        let Some((resource, object)) = like.and_then(|(_, r)| Some((r.clone(), resource_object(&r)?))) else { return Ok(J::Null) };
        let Some((_, path, index)) = self.holders(&object).into_iter().next() else { return Ok(J::Null) };
        let (index, width, height) = if resource.to_ascii_lowercase().ends_with(".swf") {
            let model = self.plain_movie(&path, index)?;
            let ed = self.editor(&path)?;
            let i = at_path(ed, &model).ok_or("the movie is gone")?;
            let m = Movie::parse(&ed.with_object(i, media::swf_export)??)?;
            let (_, img) = main_image(&m).ok_or("the movie draws no single picture")?;
            (beside(ed, i, image_object(&img))?, img.width as u32, img.height as u32)
        } else {
            let (w, h) = texture_size(self.editor(&path)?, index)?;
            (index, w, h)
        };
        Ok(json!({ "resource": resource, "width": width, "height": height, "path": path, "index": index }))
    }

    /// `mcts.thumbs {items?: [id], bots?: [id], objects?: [path], maxSize?}` → `{key: {png, path, index}}`: the
    /// icon of each item (an item id), the portrait of each champion (`bot:<id>`, its default skin's
    /// icon) and each texture asked for by path, at most `maxSize` wide. What has no picture is left out.
    pub(super) fn mcts_thumbs(&mut self, p: &J) -> Res<J> {
        let max = opt_u(p, "maxSize").unwrap_or(96) as u32;
        let ids = |k: &str| -> Vec<u64> { p.get(k).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_u64()).collect() };
        let mut wanted: Vec<(String, String)> = Vec::new();
        let items = ids("items");
        if !items.is_empty() {
            let icons = self.mcts()?.icons(&json!({ "items": items }))?;
            wanted.extend(icons["items"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))));
        }
        for bot in ids("bots") {
            let icons = self.mcts()?.icons(&json!({ "bot": bot }))?;
            if let Some(name) = icons["defaultSkin"].as_u64().and_then(|d| icons["items"][d.to_string()].as_str()) {
                wanted.push((format!("bot:{bot}"), name.to_string()));
            }
        }
        wanted.extend(p.get("objects").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_str()).map(|o| (o.to_string(), o.to_string())));
        let mut out = Map::new();
        for (k, resource) in wanted {
            if let Ok((png, path, index)) = self.thumb(&resource, max) {
                out.insert(k, json!({ "png": self.bins.add(png), "path": path, "index": index }));
            }
        }
        Ok(J::Object(out))
    }

    /// A resource's picture as a PNG at most `max` wide, a texture or the one a movie draws, and
    /// the package and export holding it.
    fn thumb(&mut self, resource: &str, max: u32) -> Res<(Vec<u8>, String, usize)> {
        let object = resource_object(resource).ok_or("no picture")?;
        // `SkinIcon_Cassie.…` is in CASSIE_UI_ASSETS_SF: found without the index of every package.
        let own = object.split('.').next().and_then(|g| g.split_once('_')).map(|(_, who)| format!("{who}_UI_ASSETS_SF"));
        let own = own.and_then(|n| self.packages.iter().find(|w| w.name.eq_ignore_ascii_case(&n)).map(|w| w.path.to_string_lossy().to_string()));
        let mut at = None;
        if let Some(path) = own {
            at = at_path(self.editor(&path)?, &object).map(|i| (path, i));
        }
        let (path, index) = match at {
            Some(at) => at,
            None => {
                self.index_all();
                let owners = self.path_owners();
                let name = index_lookup(&owners, &self.packages, &object).ok_or("in no package")?;
                let path = self.package_file(&name).ok_or("in no package")?;
                let i = at_path(self.editor(&path)?, &object).ok_or("the object is gone")?;
                (path, i)
            }
        };
        let index = if resource.to_ascii_lowercase().ends_with(".swf") {
            let ed = self.editor(&path)?;
            let m = Movie::parse(&ed.with_object(index, media::swf_export)??)?;
            let (_, img) = main_image(&m).ok_or("the movie draws no single picture")?;
            beside(ed, index, image_object(&img))?
        } else {
            index
        };
        let o = self.texture_object(&path, index)?;
        let db = self.db()?;
        let src = self.src.as_ref().ok_or("no workspace")?;
        let ed = self.editors.get(&key(&path)).ok_or("not open")?;
        Ok((texture_ops::export_png_thumb(db, &ed.pkg, &ed.name, src, index, &o, max)?, path, index))
    }

    /// `mcts.create` with a picture already in the packages: taken out again when the rows fail.
    fn create_with(&mut self, p: &J, picture: Picture) -> Res<J> {
        let mut q = p.clone();
        q["iconResource"] = json!(picture.resource);
        match self.mcts_mut().and_then(|ws| Ok(ws.create(&q)?)) {
            Ok(mut out) => {
                let mut picture = picture;
                picture.packages.sort();
                picture.packages.dedup();
                out["packages"] = json!(picture.packages);
                let mut warnings = out["warnings"].as_array().cloned().unwrap_or_default();
                warnings.extend(picture.warnings.into_iter().map(J::from));
                out["warnings"] = J::Array(warnings);
                Ok(out)
            }
            Err(e) => {
                self.undo_in(&picture.packages);
                Err(e)
            }
        }
    }

    fn undo_in(&mut self, packages: &[String]) {
        for path in packages {
            if let Ok(ed) = self.editor(path) {
                ed.undo();
            }
        }
    }

    /// Every package holding an object, with its file and export: as edited
    /// for the open ones.
    fn holders(&mut self, object: &str) -> Vec<(String, String, usize)> {
        self.index_all();
        let packages: Vec<(String, String)> = self.packages.iter().map(|w| (w.name.clone(), w.path.to_string_lossy().to_string())).collect();
        let mut out = Vec::new();
        for (name, path) in packages {
            let k = key(&path);
            let at = match self.editors.get(&k) {
                Some(ed) => at_path(ed, object),
                None => {
                    let index = self.index.entry(k).or_insert_with(|| build_index(Path::new(&path)));
                    (0..index.len()).find(|&i| index.path_is(i, object))
                }
            };
            out.extend(at.map(|i| (name, path, i)));
        }
        out
    }

    /// Add picture `file` to every package that holds `like` (a resource
    /// name), as a copy of it: a texture, or a movie drawing one. Its name
    /// starts like the original's (`Avatar_`, `Spray_`; or `prefix`) and ends
    /// with `name`; `bars` puts a picture of another shape between
    /// black bars instead of stretching it. One undo step per package; none is changed
    /// when it fails.
    fn add_picture(&mut self, like: &str, prefix: Option<&str>, name: &str, file: &Path, bars: bool) -> Res<Picture> {
        let object = resource_object(like).ok_or("what this is made from has no picture to replace: pick another template")?;
        let movie = like.to_ascii_lowercase().ends_with(".swf");
        let holders = self.holders(&object);
        if holders.is_empty() {
            return Err(format!("the picture {object} to copy is in no package of the game folder").into());
        }
        let (group, leaf) = object.rsplit_once('.').ok_or_else(|| format!("{object} is in no group"))?;
        let group = group.to_string();
        let prefix = prefix.unwrap_or_else(|| leaf.split('_').next().unwrap_or(leaf));
        let base = match words(name) {
            w if w.is_empty() => format!("{prefix}_New"),
            w => format!("{prefix}_{w}"),
        };
        let resource_of = |n: &str| if movie { format!("..\\{}\\{n}.swf", group.replace('.', "\\")) } else { format!("{group}.{n}") };
        let mut new = base.clone();
        let mut k = 2;
        while self.mcts()?.has_resource(&resource_of(&new))? || !self.holders(&format!("{group}.{new}")).is_empty() {
            new = format!("{base}_{k}");
            k += 1;
        }

        let mut warnings = Vec::new();
        if holders.len() > 8 {
            warnings.push(format!("The picture goes into {} packages, because the one it replaces is in all of them. A template with another picture may need fewer.", holders.len()));
        }
        // The same movie is copied in every package.
        let model = if movie { self.plain_movie(&holders[0].1, holders[0].2)? } else { object.clone() };
        if !model.eq_ignore_ascii_case(&object) {
            warnings.push(format!("{leaf} is animated or drawn from several pictures, so the new one is laid out like {}.", model.rsplit('.').next().unwrap_or(&model)));
        }
        let db = self.db()?;
        let mut done: Vec<String> = Vec::new();
        for (package, path, _) in &holders {
            let ed = self.editor(path)?;
            let mut notes = Vec::new();
            ed.begin_undo(format!("add picture {new}"));
            let result = (|| -> Res<()> {
                let like = at_path(ed, &model).ok_or_else(|| format!("{package} has no {model}"))?;
                if movie {
                    return copy_movie(db, ed, like, &new, file, bars, &mut notes);
                }
                let (w, h) = texture_size(ed, like)?;
                let source = picture_source(file, w, h, bars, &mut notes)?;
                copy_texture(db, ed, like, &new, source).map(|_| ())
            })();
            ed.end_undo();
            done.push(path.clone());
            if let Err(e) = result {
                self.undo_in(&done);
                return Err(e);
            }
            for n in notes {
                if !warnings.contains(&n) {
                    warnings.push(n);
                }
            }
        }
        Ok(Picture { resource: resource_of(&new), packages: done, warnings })
    }

    /// The movie to copy for a new picture: movie `i` when it draws one, else
    /// the one of its group that does with the fewest images. Its object path.
    fn plain_movie(&mut self, path: &str, i: usize) -> Res<String> {
        let ed = self.editor(path)?;
        let outer = ed.pkg.exports[i].outer;
        let mut best: Option<(usize, usize)> = None;
        for j in std::iter::once(i).chain((0..ed.pkg.exports.len()).filter(|&j| j != i)) {
            if ed.pkg.exports[j].outer != outer || !ed.pkg.class_name_of(PackageIndex::export(j)).eq_ignore_ascii_case("SwfMovie") {
                continue;
            }
            let Ok(Ok(bytes)) = ed.with_object(j, media::swf_export) else { continue };
            let Ok(m) = Movie::parse(&bytes) else { continue };
            if main_image(&m).is_none() {
                continue;
            }
            if j == i {
                best = Some((0, i));
                break;
            }
            let images = m.tags.iter().filter(|t| external_image(t).is_some()).count();
            if best.is_none_or(|(n, _)| images < n) {
                best = Some((images, j));
            }
        }
        let (_, j) = best.ok_or("no movie of this group draws a single picture to copy")?;
        Ok(ed.pkg.object_path(PackageIndex::export(j)))
    }

    /// `mcts.create {kind: "map", file, name, mode, dir?, picture?}`: a map
    /// from the package `file`. It is written to `dir` (default: next to
    /// `file`) under the name servers read the mode from, with the levels it
    /// streams that lie next to it, and remembered as new files of the game
    /// for the mod cooker. A file whose name already fits stays where it is.
    fn create_map(&mut self, p: &J) -> Res<J> {
        let source = PathBuf::from(s(p, "file")?);
        let name = s(p, "name")?.trim().to_string();
        let mode = opt_s(p, "mode").unwrap_or_else(|| "siege".into());
        if name.is_empty() {
            return Err("the map needs a name".into());
        }
        if !source.extension().is_some_and(|e| e.eq_ignore_ascii_case("upk")) {
            return Err("pick the map's .upk file".into());
        }
        let cooked = self.dir()?.to_path_buf();
        if self.editors.get(&key(&source.to_string_lossy())).is_some_and(|ed| ed.is_dirty()) {
            return Err("save the map before making it a map of the game".into());
        }
        let stem = source.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let file = map_file(&name, &mode, &stem)?;
        let db = self.db()?;
        let mut ed = Editor::open(db, &source)?;
        if crate::map::level_export(&ed.pkg).is_none() {
            return Err(format!("{stem}.upk holds no level: it is not a map").into());
        }
        let same = |a: &Path, b: &Path| key(&a.to_string_lossy()) == key(&b.to_string_lossy());
        let target = cooked.join(format!("{file}.upk"));
        if self.mcts()?.has_resource(&format!("{file}.tgm"))? || (find_file(&cooked, &file).is_some() && !same(&target, &source)) {
            return Err(format!("the game already has a map called {file}: pick another name").into());
        }
        let beside = source.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        let dir = opt_s(p, "dir").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| beside.clone());
        let out = dir.join(format!("{file}.upk"));
        if !same(&out, &source) && out.exists() {
            return Err(format!("{} already exists", out.display()).into());
        }

        // The levels it streams: the game's, or files to ship with it.
        let mut warnings: Vec<String> = Vec::new();
        let mut levels: Vec<(PathBuf, String)> = Vec::new();
        for level in crate::map::streamed_levels(&mut ed) {
            if find_file(&cooked, &level).is_some() || level.eq_ignore_ascii_case("None") {
                continue;
            }
            match find_file(&beside, &level) {
                Some(f) => {
                    if crate::server::client_only(&level) {
                        warnings.push(format!("A server leaves out the level {level}: its name reads as a screen's. Rename it."));
                    }
                    // Spelled as its file is.
                    let level = f.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or(level);
                    levels.push((f, level));
                }
                None => warnings.push(format!("The level {level} it loads is neither in the game nor next to the map.")),
            }
        }

        let picture = match opt_s(p, "picture").filter(|f| !f.is_empty()) {
            Some(f) => {
                let (_, like) = self.mcts()?.map_picture()?.ok_or("the game has no map picture to copy")?;
                Some(self.add_picture(&like, Some("Map"), &name, Path::new(&f), false)?)
            }
            None => None,
        };
        // The files, then the rows; both are taken back when either fails.
        let mut written: Vec<PathBuf> = Vec::new();
        let pictures: Vec<String> = picture.iter().flat_map(|p| p.packages.clone()).collect();
        let files = (|| -> Res<Vec<(PathBuf, PathBuf)>> {
            std::fs::create_dir_all(&dir)?;
            let mut files = Vec::new();
            if !same(&out, &source) {
                written.push(out.clone());
                self.write_level(&mut ed, &source, &file, Some(&out))?;
            } else if self.write_level(&mut ed, &source, &file, None)? {
                return Err(format!("{file}.upk needs textures copied into it and is already in its place. Pick another folder for the map").into());
            }
            files.push((target.clone(), out.clone()));
            for (from, level) in &levels {
                let to = dir.join(format!("{level}.upk"));
                let mut ed = Editor::open(db, from)?;
                if !same(&to, from) {
                    // Another map may have brought the same level.
                    if to.exists() && std::fs::read(&to)? != std::fs::read(from)? {
                        return Err(format!("{} already exists and is another file", to.display()).into());
                    }
                    if !to.exists() {
                        written.push(to.clone());
                        self.write_level(&mut ed, from, level, Some(&to))?;
                    }
                } else if self.write_level(&mut ed, from, level, None)? {
                    return Err(format!("{level}.upk needs textures copied into it and is already in its place. Pick another folder for the map").into());
                }
                files.push((cooked.join(format!("{level}.upk")), to));
            }
            Ok(files)
        })();
        let made = files.and_then(|files| {
            let mut q = p.clone();
            q["file"] = json!(file);
            q["name"] = json!(name);
            q.as_object_mut().map(|o| o.remove("iconResource"));
            if let Some(p) = &picture {
                q["iconResource"] = json!(p.resource);
            }
            Ok((self.mcts_mut()?.create(&q)?, files))
        });
        let (mut r, files) = match made {
            Ok(r) => r,
            Err(e) => {
                self.undo_in(&pictures);
                for f in written {
                    let _ = std::fs::remove_file(f);
                }
                return Err(e);
            }
        };
        for (target, file) in &files {
            if same(target, file) {
                // Already in the game folder: a file the game did not have.
                if let Err(e) = crate::basestore::record_new(file) {
                    warnings.push(format!("{}: {e}", file.display()));
                }
            } else {
                crate::copies::add(target, file);
            }
        }
        let mut all = r["warnings"].as_array().cloned().unwrap_or_default();
        all.extend(warnings.into_iter().chain(picture.into_iter().flat_map(|p| p.warnings)).map(J::from));
        r["warnings"] = J::Array(all);
        r["packages"] = json!(pictures);
        r["files"] = json!(files.iter().map(|(_, f)| f.to_string_lossy().to_string()).collect::<Vec<_>>());
        Ok(r)
    }

    /// Write level `ed` (the file `source`) to `out` as package `name`. A
    /// level's light maps are in the texture caches under the name of the
    /// package the game shipped them in; under a name the game does not know
    /// they would be lost, so they move into the file. Whether the file
    /// needed that; `out` = `None` only asks.
    fn write_level(&mut self, ed: &mut Editor<'static>, source: &Path, name: &str, out: Option<&Path>) -> Res<bool> {
        let src = self.src.clone().ok_or("no workspace open")?;
        let lost: Vec<usize> = (0..ed.pkg.exports.len())
            .filter(|&i| {
                let path = texture_ops::engine_path(&ed.pkg, name, i);
                cached_mips(ed, i).into_iter().any(|(mi, m)| matches!(src.locate(&path, mi, &m), crate::texcache::MipLocation::Missing))
            })
            .collect();
        let Some(out) = out else { return Ok(!lost.is_empty()) };
        if lost.is_empty() {
            std::fs::copy(source, out)?;
            return Ok(false);
        }
        let origin = self.shipped_as(ed, &lost, &src).ok_or_else(|| {
            format!("{} of the textures of {} are in the game's texture caches under the level's original file name, and it cannot be told which that is. Give the file its original name back and try again", lost.len(), source.display())
        })?;
        for i in lost {
            let from = texture_ops::engine_path(&ed.pkg, &origin, i);
            let mut o = ed.object(i)?.clone();
            let obscured = ed.obscured;
            texture_ops::inline_cached_mips(&mut ed.pkg, &mut o, &src, &from, obscured)?;
            ed.replace_object(i, o)?;
            ed.mark_dirty(i);
        }
        ed.save_copy(out)?;
        Ok(true)
    }

    /// The package of the game textures `lost` of `ed` were shipped in: the
    /// only one the caches have all of them for, every mip of a fitting size.
    fn shipped_as(&self, ed: &mut Editor<'static>, lost: &[usize], src: &TextureSource) -> Option<String> {
        let mips: Vec<(usize, Vec<(usize, crate::texture::Mip)>)> = lost.iter().map(|&i| (i, cached_mips(ed, i))).collect();
        let mut names = self.packages.iter().map(|p| &p.name).filter(|name| {
            mips.iter().all(|(i, mips)| {
                let path = texture_ops::engine_path(&ed.pkg, name, *i);
                mips.iter().all(|(mi, m)| match src.locate(&path, *mi, m) {
crate::texcache::MipLocation::Cache { size, .. } => {
                        // DXT1 or DXT5 blocks: the package keeps no size of its own.
                        let blocks = (m.size_x as u32).div_ceil(4) as i32 * (m.size_y as u32).div_ceil(4) as i32;
                        size == blocks * 8 || size == blocks * 16
                    }
                    _ => false,
                })
            })
        });
        let first = names.next()?.clone();
        names.next().is_none().then_some(first)
    }

    /// `mcts.check`: `Workspace::check`, and whether the pictures and the
    /// map's file it names exist.
    pub(super) fn mcts_check(&mut self, p: &J) -> Res<J> {
        let mut r = self.mcts()?.check(p)?;
        let mut problems = r["problems"].as_array().cloned().unwrap_or_default();
        let mut add = |code: &str, message: String| problems.push(json!({ "code": code, "message": message }));
        let pictures: Vec<String> = r["pictures"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
        for name in pictures {
            let Some(object) = resource_object(&name) else { continue };
            let holders = self.holders(&object);
            if holders.is_empty() {
                add("icon", format!("Its picture {object} is in no package."));
            } else if name.to_ascii_lowercase().ends_with(".swf") {
                for package in MOVIE_PACKAGES {
                    if !holders.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(package)) {
                        add("icon", format!("Its picture {object} is missing in {package}."));
                    }
                }
            }
        }
        if let Some(file) = r["file"].as_str() {
            let cooked = self.dir()?.to_path_buf();
            let name = format!("{file}.upk");
            let shipped = || crate::copies::all().into_iter().any(|(original, _, _)| original.parent() == Some(&cooked) && original.file_name().is_some_and(|f| f.eq_ignore_ascii_case(&name)));
            if find_file(&cooked, file).is_none() && !shipped() {
                add("file", format!("Its file {name} is not in the game folder or your mod."));
            }
        }
        r["ok"] = json!(problems.is_empty());
        r["problems"] = J::Array(problems);
        Ok(r)
    }
}

/// The package `name` (without `.upk`) of a folder, ignoring case.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let file = format!("{name}.upk");
    let exact = dir.join(&file);
    if exact.is_file() {
        return Some(exact);
    }
    std::fs::read_dir(dir).ok()?.flatten().find(|e| e.file_name().eq_ignore_ascii_case(&file)).map(|e| e.path())
}

#[cfg(test)]
mod tests {
    #[test]
    fn bars_go_around_the_picture() {
        let rgba = [9u8; 4 * 2 * 4];
        let (w, h, out) = super::with_bars(4, 2, &rgba, 1.0);
        assert_eq!((w, h), (4, 4));
        let rows: Vec<&[u8]> = out.chunks(16).collect();
        assert_eq!(rows[0], [0, 0, 0, 255].repeat(4));
        assert_eq!((rows[1], rows[2]), (&rgba[..16], &rgba[16..]));
        assert_eq!(rows[3], rows[0]);
        let (w, h, out) = super::with_bars(4, 2, &rgba, 4.0);
        assert_eq!((w, h), (8, 2));
        assert_eq!(out[..12], [0, 0, 0, 255, 0, 0, 0, 255, 9, 9, 9, 9]);
        let (w, h, out) = super::with_bars(4, 2, &rgba, 2.0);
        assert_eq!((w, h, out == rgba), (4, 2, true));
    }
}
