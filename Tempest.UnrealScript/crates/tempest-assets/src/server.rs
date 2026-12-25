//! Client → dedicated server: strip the payload a server never uses.
//!
//! A dedicated server never renders, plays audio, or compiles shaders:
//!
//! | class | stripped |
//! | --- | --- |
//! | `Texture`, `Texture2D`, `TextureMovie` | mips, mip caches, source art, `FirstResourceMemMip` |
//! | `SkeletalMesh` | per-LOD GPU vertex/colour/index buffers, chunk vertices, influences, adjacency (`mesh::Layout::server`) |
//! | `StaticMesh` | LOD GPU vertex/colour/index buffers; collision and bounds stay |
//! | `StaticMeshComponent` | per-LOD light map (`LightMap::None`) and override vertex colours |
//! | `SoundNodeWave` | all nine bulk members |
//! | `ShaderCache` | removed everywhere except `Engine` and `Startup` (references cleared) |
//!
//! Object indices stay unchanged so object references, `NetIndex` values, and
//! object paths remain identical to the client build.

use std::path::{Path, PathBuf};

use tempest_unrealscript::par;
use tempest_upk::io::PackageIndex;

use crate::bulk::BulkData;
use crate::edit::Editor;
use crate::level::{LightMap, StaticMeshComponent};
use crate::mesh::{BulkArray, SkeletalMesh, StaticLodModel, StaticMesh, StaticMeshRenderData};
use crate::misc::SoundNodeWave;
use crate::object::{Native, Parsed};
use crate::reflect::ClassDb;
use crate::texture::{Texture2D, TextureBase, TextureMovie};

/// How many exports of each kind were stripped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stripped {
    pub textures: usize,
    pub meshes: usize,
    pub components: usize,
    pub sounds: usize,
    pub shader_caches: usize,
    pub cleared_references: usize,
}

impl Stripped {
    pub fn is_empty(&self) -> bool {
        self.textures + self.meshes + self.components + self.sounds + self.shader_caches == 0
    }

    pub fn add(&mut self, o: &Stripped) {
        self.textures += o.textures;
        self.meshes += o.meshes;
        self.components += o.components;
        self.sounds += o.sounds;
        self.shader_caches += o.shader_caches;
        self.cleared_references += o.cleared_references;
    }
}

/// What happened to one package.
#[derive(Clone, Debug, Default)]
pub struct PackageOutcome {
    pub name: String,
    pub before: u64,
    pub after: u64,
    pub stripped: Stripped,
    pub verified: bool,
    pub unchanged: bool,
    pub note: Option<String>,
}

impl PackageOutcome {
    pub fn is_ok(&self) -> bool {
        self.note.is_none()
    }
}

// ---------------------------------------------------------------------------
// Payload stripping (in place, on parsed objects)
// ---------------------------------------------------------------------------

fn zero<T: Default + PartialEq>(slot: &mut T) -> bool {
    if *slot == T::default() {
        return false;
    }
    *slot = T::default();
    true
}

fn clear_vec<T>(v: &mut Vec<T>) -> bool {
    if v.is_empty() {
        return false;
    }
    v.clear();
    true
}

fn clear_bulk(b: &mut BulkData) -> bool {
    let has_payload = b.inline.as_ref().is_some_and(|d| !d.is_empty()) || (b.is_inline() && b.size_on_disk > 0);
    if !has_payload {
        return false;
    }
    b.set_inline(&[], false, false);
    // Match the re-read form (empty inline payload, not missing).
    b.inline = Some(Vec::new());
    true
}

fn clear_bulk_array(a: &mut BulkArray) -> bool {
    if a.count == 0 && a.data.is_empty() {
        return false;
    }
    a.count = 0;
    a.data.clear();
    true
}

pub fn strip_texture(t: &mut Texture2D) -> bool {
    clear_vec(&mut t.mips)
        | clear_vec(&mut t.cached_pvrtc_mips)
        | clear_vec(&mut t.cached_atitc_mips)
        | clear_vec(&mut t.cached_etc_mips)
        | clear_bulk(&mut t.source_art)
        | clear_bulk(&mut t.cached_flash_mips)
}

pub fn strip_texture_base(t: &mut TextureBase) -> bool {
    clear_bulk(&mut t.source_art)
}

pub fn strip_texture_movie(t: &mut TextureMovie) -> bool {
    clear_bulk(&mut t.source_art) | clear_bulk(&mut t.data)
}

pub fn strip_sound_wave(t: &mut SoundNodeWave) -> bool {
    t.bulks.iter_mut().fold(false, |changed, b| changed | clear_bulk(b))
}

fn strip_lod_model(l: &mut StaticLodModel) -> bool {
    let mut changed = clear_bulk_array(&mut l.index_container.indices)
        | zero(&mut l.num_vertices)
        | clear_vec(&mut l.vertex_influences)
        | clear_bulk_array(&mut l.adjacency_index_container.indices);
    for s in &mut l.sections {
        changed |= zero(&mut s.num_triangles) | zero(&mut s.base_index);
    }
    for c in &mut l.chunks {
        changed |= clear_vec(&mut c.rigid_vertices) | clear_vec(&mut c.soft_vertices) | zero(&mut c.base_vertex_index);
    }
    changed |= l.vertex_buffer.data.take().is_some();
    if let Some(Some(_)) = &l.color_vb {
        l.color_vb = Some(None);
        changed = true;
    }
    changed
}

pub fn strip_skeletal_mesh(m: &mut SkeletalMesh) -> bool {
    m.lod_models.iter_mut().chain(m.source_data.as_deref_mut()).fold(false, |c, lod| c | strip_lod_model(lod))
}

fn strip_static_render_data(d: &mut StaticMeshRenderData) -> bool {
    d.vertex_buffer.data.take().is_some()
        | d.color_vb.data.take().is_some()
        | clear_bulk_array(&mut d.index_buffer)
        | clear_bulk_array(&mut d.wireframe_index_buffer)
        | clear_bulk_array(&mut d.adjacency_index_buffer)
}

pub fn strip_static_mesh(m: &mut StaticMesh) -> bool {
    m.lod_models.iter_mut().chain(m.source_data.as_deref_mut()).fold(false, |c, lod| c | strip_static_render_data(lod))
}

pub fn strip_static_mesh_component(c: &mut StaticMeshComponent) -> bool {
    let mut changed = false;
    for lod in &mut c.lod_data {
        if !matches!(lod.light_map, LightMap::None) {
            lod.light_map = LightMap::None;
            changed = true;
        }
        if let Some(vb) = lod.override_vertex_colors.as_mut() {
            changed |= vb.data.take().is_some();
        }
    }
    changed
}

pub fn strip_native(native: &mut Native) -> bool {
    match native {
        Native::Texture2D(t) => strip_texture(t),
        Native::Texture(t) => strip_texture_base(t),
        Native::TextureMovie(t) => strip_texture_movie(t),
        Native::SkeletalMesh(m) => strip_skeletal_mesh(m),
        Native::StaticMesh(m) => strip_static_mesh(m),
        Native::StaticMeshComponent(c) => strip_static_mesh_component(c),
        Native::SoundNodeWave(w) => strip_sound_wave(w),
        _ => false,
    }
}

/// Packages whose default/debug material shader maps the client renderer
/// resolves before the first frame.
pub const KEEPS_SHADER_CACHES: [&str; 2] = ["Engine", "Startup"];

pub fn keeps_shader_caches(package: &str) -> bool {
    KEEPS_SHADER_CACHES.iter().any(|name| package.eq_ignore_ascii_case(name))
}

const STRIPPABLE_BASES: [&str; 7] = [
    "Texture",
    "Texture2D",
    "TextureMovie",
    "StaticMesh",
    "SkeletalMesh",
    "StaticMeshComponent",
    "SoundNodeWave",
];

/// Strip a whole package in place.
pub fn strip_editor(ed: &mut Editor) -> Stripped {
    let mut out = Stripped::default();
    let count = ed.package().exports.len();
    let dropped_prop = ed.package().find_name("FirstResourceMemMip");
    let keeps_caches = keeps_shader_caches(&ed.name);
    for i in 0..count {
        let is_shader_cache;
        let maybe_strippable;
        {
            let class = ed.package().class_name_of(PackageIndex::export(i));
            is_shader_cache = class.eq_ignore_ascii_case("ShaderCache");
            maybe_strippable = !is_shader_cache && STRIPPABLE_BASES.iter().any(|b| ed.db().class_is_a(&class, b));
        }
        if is_shader_cache {
            if !keeps_caches {
                if let Ok(cleared) = ed.delete(i) {
                    out.shader_caches += 1;
                    out.cleared_references += cleared;
                }
            }
            continue;
        }
        if !maybe_strippable {
            continue;
        }
        let Ok(Parsed::Object(obj)) = ed.parsed(i) else { continue };
        let mut changed = strip_native(&mut obj.native);
        if let Some(prop_idx) = dropped_prop {
            if matches!(obj.native, Native::Texture2D(_) | Native::Texture(_)) {
                let before = obj.properties.len();
                obj.properties.retain(|p| p.name.index != prop_idx);
                changed |= obj.properties.len() != before;
            }
        }
        if !changed {
            continue;
        }
        let bucket = match &obj.native {
            Native::SkeletalMesh(_) | Native::StaticMesh(_) => &mut out.meshes,
            Native::StaticMeshComponent(_) => &mut out.components,
            Native::SoundNodeWave(_) => &mut out.sounds,
            _ => &mut out.textures,
        };
        *bucket += 1;
        ed.mark_dirty(i);
    }
    out
}

// ---------------------------------------------------------------------------
// Package selection
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub keep: Vec<String>,
    pub drop: Vec<String>,
    pub keep_client_only: bool,
}

const CLIENT_ONLY: [&str; 10] = [
    "ui", "lobby", "trans", "spectator", "spray", "emote", "announcer", "vox", "vgs", "deathstamp",
];

/// The game's own packages that run such a word into another one.
const CLIENT_ONLY_JOINED: [&str; 11] = [
    "gameui", "lobbyui", "globalui", "spectatorui", "spectatorrefs", "lobbyrefs",
    "globaltransition", "globalemoteassets", "sprayassets", "announcerpackassets", "deathstampassets",
];

const PRELOADED: [&str; 14] = [
    "core", "engine", "startup", "gfxui", "ipdrv", "gameframework", "platformcommon",
    "windrv", "vivox", "tggame", "tgclient", "battlegame", "battleclient", "tggamecontent",
];

fn strip_upk_stem(file: &str) -> &str {
    file.get(..file.len().saturating_sub(4))
        .filter(|_| file.len() >= 4 && file[file.len() - 4..].eq_ignore_ascii_case(".upk"))
        .unwrap_or(file)
}

/// Whether a lower-case name is a map's: `<name>_p`, with a version after it or not.
pub fn is_map(stem: &str) -> bool {
    let name = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let name = if name.len() < stem.len() { name.strip_suffix("_v").or_else(|| name.strip_suffix('v')).unwrap_or(stem) } else { stem };
    name.ends_with("_p")
}

/// Whether a package is only loaded by a screen (`_UI_`, lobby, voice lines…).
/// The parts of the name between underscores count, not any run of letters:
/// `Ruins` holds "ui". `ServerContent.IsClientOnlyPackage` of the CLI is the
/// same rule; `data/client-only-packages.txt` holds examples both are tested on.
pub fn client_only(file: &str) -> bool {
    let stem = strip_upk_stem(file).to_ascii_lowercase();
    if stem.starts_with("lobbymap") || stem == "guidcache" || PRELOADED.contains(&stem.as_str()) || is_map(&stem) {
        return false;
    }
    stem.split('_').any(|part| CLIENT_ONLY.contains(&part) || CLIENT_ONLY.contains(&part.trim_end_matches('s')) || CLIENT_ONLY_JOINED.contains(&part))
}

impl Selection {
    pub fn drop_pattern_matches(patterns: &[String], file: &str) -> bool {
        let name = file.to_ascii_lowercase();
        patterns.iter().any(|p| wildcard_match(&p.to_ascii_lowercase(), &name))
    }

    pub fn keeps(&self, file: &str) -> bool {
        if !self.keep_client_only && client_only(file) {
            return false;
        }
        if !self.keep.is_empty() {
            let bare = strip_upk_stem(file);
            if !self.keep.iter().any(|k| strip_upk_stem(k).eq_ignore_ascii_case(bare)) {
                return false;
            }
        }
        !Self::drop_pattern_matches(&self.drop, file)
    }
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&b| b == b'*')
}

fn list_upk_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("upk")) {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// Sorted `.upk` file names in `dir` (for `--keep-from`).
pub fn package_names(dir: &Path) -> std::io::Result<Vec<String>> {
    Ok(list_upk_files(dir)?
        .into_iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect())
}

// ---------------------------------------------------------------------------
// Converting a directory
// ---------------------------------------------------------------------------

fn fallback_unchanged(outcome: &mut PackageOutcome, src: &Path, dest: Option<&Path>, in_place: bool, note: String) {
    outcome.after = outcome.before;
    outcome.unchanged = true;
    outcome.note = if !in_place {
        if let Some(d) = dest {
            if let Err(e) = std::fs::copy(src, d) {
                Some(format!("{note}; copying failed: {e}"))
            } else {
                Some(note)
            }
        } else {
            Some(note)
        }
    } else {
        Some(note)
    };
}

/// Convert one package into `out_dir` (or dry-run when `None`), verifying the
/// written image and falling back to an unchanged copy on any failure.
pub fn convert_package(db: &ClassDb, src: &Path, out_dir: Option<&Path>) -> PackageOutcome {
    let file_name = src.file_name().unwrap_or_default();
    let mut outcome = PackageOutcome {
        name: src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        before: std::fs::metadata(src).map(|m| m.len()).unwrap_or(0),
        ..Default::default()
    };
    let dest = out_dir.map(|d| d.join(file_name));
    let in_place = dest.as_deref().is_some_and(|d| same_path(d, src));

    let mut ed = match Editor::open(db, src) {
        Ok(e) => e,
        Err(e) => {
            fallback_unchanged(&mut outcome, src, dest.as_deref(), in_place, format!("not readable: {e}"));
            return outcome;
        }
    };
    let stripped = strip_editor(&mut ed);
    outcome.stripped = stripped;
    if stripped.is_empty() {
        outcome.after = outcome.before;
        outcome.unchanged = true;
        outcome.verified = true;
        if let Some(d) = dest.as_deref().filter(|_| !in_place) {
            if let Err(e) = std::fs::copy(src, d) {
                outcome.note = Some(format!("copying failed: {e}"));
            }
        }
        return outcome;
    }
    let bytes = ed.bytes();
    outcome.after = bytes.len() as u64;
    let Some(dest) = dest.as_deref() else {
        outcome.verified = true;
        return outcome;
    };

    let staging = dest.with_file_name(format!(".{}.strip-tmp", file_name.to_string_lossy()));
    if let Err(e) = std::fs::write(&staging, &bytes) {
        let _ = std::fs::remove_file(&staging);
        fallback_unchanged(&mut outcome, src, Some(dest), in_place, format!("write failed: {e}"));
        return outcome;
    }
    let check = crate::verify::verify_package(db, &staging, false);
    if check.error.is_some() || check.mismatches != 0 || !check.image_identical {
        let why = check.error.unwrap_or_else(|| {
            format!("{} export(s) did not re-encode (image identical: {})", check.mismatches, check.image_identical)
        });
        let _ = std::fs::remove_file(&staging);
        fallback_unchanged(&mut outcome, src, Some(dest), in_place, format!("stripped package failed verification: {why}"));
        return outcome;
    }
    if let Err(e) = std::fs::rename(&staging, dest) {
        let _ = std::fs::remove_file(&staging);
        fallback_unchanged(&mut outcome, src, Some(dest), in_place, format!("could not replace the package: {e}"));
        return outcome;
    }
    outcome.verified = true;
    outcome
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.components().eq(b.components()),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub outcomes: Vec<PackageOutcome>,
    pub dropped: Vec<String>,
    pub dropped_bytes: u64,
    pub kept: usize,
    pub before: u64,
    pub after: u64,
    pub stripped: Stripped,
}

impl Report {
    pub fn fallbacks(&self) -> impl Iterator<Item = &PackageOutcome> {
        self.outcomes.iter().filter(|o| !o.is_ok())
    }

    /// `(converted, dropped, unchanged)`.
    pub fn counts(&self) -> (usize, usize, usize) {
        let unchanged = self.outcomes.iter().filter(|o| o.unchanged).count();
        (self.outcomes.len() - unchanged, self.dropped.len(), unchanged)
    }
}

pub fn convert_dir(db: &ClassDb, src: &Path, out: Option<&Path>, selection: &Selection) -> std::io::Result<Report> {
    if let Some(out) = out {
        std::fs::create_dir_all(out)?;
    }
    let mut report = Report::default();
    let mut convert = Vec::new();
    for path in list_upk_files(src)? {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if selection.keeps(&file) {
            convert.push(path);
        } else {
            report.dropped_bytes += std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            report.dropped.push(file);
        }
    }
    report.kept = convert.len();
    let outcomes = par::map(&convert, |f| convert_package(db, f, out));
    for o in &outcomes {
        report.before += o.before;
        report.after += o.after;
        report.stripped.add(&o.stripped);
    }
    report.outcomes = outcomes;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bulk::flags as bulk;
    use crate::texture::Mip;

    #[test]
    fn bulk_array_keeps_element_size() {
        let mut a = BulkArray { elem_size: 2, count: 4, data: vec![0; 8] };
        assert!(clear_bulk_array(&mut a));
        assert_eq!((a.elem_size, a.count, a.data.len()), (2, 0, 0));
        assert!(!clear_bulk_array(&mut a), "already empty");
    }

    #[test]
    fn texture_keeps_properties_and_drops_mips() {
        let mut t = Texture2D {
            mips: vec![Mip::default(), Mip::default()],
            cached_etc_mips: vec![Mip::default()],
            source_art: BulkData { flags: 0, element_count: 12, size_on_disk: 12, offset_in_file: -1, inline: Some(vec![1; 12]) },
            ..Default::default()
        };
        assert!(strip_texture(&mut t));
        assert!(t.mips.is_empty() && t.cached_etc_mips.is_empty());
        assert_eq!(t.source_art, BulkData { flags: 0, element_count: 0, size_on_disk: 0, offset_in_file: -1, inline: Some(Vec::new()) });
        assert!(!strip_texture(&mut t), "idempotent");
    }

    #[test]
    fn separate_bulk_is_left_alone() {
        let before = BulkData { flags: bulk::STORE_IN_SEPARATE_FILE | bulk::UNUSED, element_count: 0, size_on_disk: -1, offset_in_file: -1, inline: None };
        let mut b = before.clone();
        assert!(!clear_bulk(&mut b));
        assert_eq!(b, before);
    }

    #[test]
    fn lod_model_drops_gpu_data_keeps_bones() {
        use crate::mesh::{SkelMeshChunk, SkelMeshSection};
        let mut l = StaticLodModel {
            sections: vec![SkelMeshSection { material_index: 1, chunk_index: 2, base_index: 300, num_triangles: 99, triangle_sorting: 0 }],
            chunks: vec![SkelMeshChunk { base_vertex_index: 77, num_rigid_vertices: 5, num_soft_vertices: 6, ..Default::default() }],
            num_vertices: 473,
            color_vb: Some(Some(BulkArray::default())),
            ..Default::default()
        };
        l.index_container.indices = BulkArray { elem_size: 2, count: 3, data: vec![0; 6] };
        l.vertex_buffer.data = Some(BulkArray { elem_size: 32, count: 473, data: vec![0; 32] });
        assert!(strip_lod_model(&mut l));
        assert_eq!((l.num_vertices, l.sections[0].num_triangles, l.sections[0].base_index, l.sections[0].material_index), (0, 0, 0, 1));
        assert_eq!((l.chunks[0].base_vertex_index, l.chunks[0].num_rigid_vertices, l.chunks[0].num_soft_vertices), (0, 5, 6));
        assert_eq!(l.index_container.indices.elem_size, 2);
        assert!(l.vertex_buffer.data.is_none());
        assert_eq!(l.color_vb, Some(None));
    }

    #[test]
    fn skeletal_mesh_round_trips_as_server_layout() {
        use tempest_upk::io::{Reader, Writer};
        let mut lod = StaticLodModel { num_vertices: 10, ..Default::default() };
        lod.index_container.indices = BulkArray { elem_size: 2, count: 3, data: vec![0; 6] };
        lod.vertex_buffer = crate::mesh::SkeletalMeshVertexBuffer {
            num_tex_coords: 1,
            use_packed_position: 1,
            data: Some(BulkArray { elem_size: 32, count: 10, data: vec![7; 32] }),
            ..Default::default()
        };
        let mut m = SkeletalMesh { lod_models: vec![lod], ..Default::default() };
        strip_skeletal_mesh(&mut m);
        let mut w = Writer::new();
        m.write(&mut w);
        let bytes = w.into_inner();
        let mut server = SkeletalMesh::read(&mut Reader::new(&bytes), crate::mesh::Layout { server: true }, false).expect("reads back as server mesh");
        assert!(server.lod_models[0].vertex_buffer.data.is_none());
        assert!(!strip_skeletal_mesh(&mut server), "already stripped");
        let mut w = Writer::new();
        server.write(&mut w);
        assert_eq!(w.into_inner(), bytes);
    }

    #[test]
    fn component_light_map_is_cleared() {
        use crate::level::StaticMeshComponentLod;
        let mut c = StaticMeshComponent {
            lod_data: vec![StaticMeshComponentLod {
                light_map: LightMap::OneD {
                    light_guids: Vec::new(),
                    owner: PackageIndex::NONE,
                    directional_samples: BulkData::default(),
                    scale_vectors: Default::default(),
                    simple_samples: BulkData::default(),
                },
                ..Default::default()
            }],
        };
        assert!(strip_static_mesh_component(&mut c));
        assert_eq!(c.lod_data[0].light_map, LightMap::None);
        assert!(!strip_static_mesh_component(&mut c), "idempotent");
    }

    #[test]
    fn selection_keep_and_drop() {
        let s = Selection { keep: vec!["Abyss_AI".into(), "Core.upk".into()], drop: Vec::new(), keep_client_only: true };
        assert!(s.keeps("Abyss_AI.upk") && s.keeps("core.upk") && !s.keeps("Abyss_Art_Props.upk"));
        let s = Selection { keep: Vec::new(), drop: vec!["*_UI_ASSETS_SF.upk".into(), "GameUI*".into()], keep_client_only: true };
        assert!(!s.keeps("VIKTOR_UI_ASSETS_SF.upk") && !s.keeps("GameUI_SF.upk") && s.keeps("VIKTOR_ASSETS_SF.upk"));
    }

    #[test]
    fn client_only_packages() {
        let mut seen = 0;
        for line in include_str!("../data/client-only-packages.txt").lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (side, name) = line.split_once(' ').unwrap();
            // The CLI asks with lower-cased paths.
            for file in [format!("{name}.upk"), format!("{name}.upk").to_ascii_lowercase()] {
                assert_eq!(client_only(&file), side == "client", "{file}");
            }
            seen += 1;
        }
        assert!(seen > 30);
        assert!(!Selection::default().keeps("GameUI_SF.upk"));
        assert!(Selection::default().keeps("TgGame.upk"));
        assert!(Selection { keep_client_only: true, ..Default::default() }.keeps("GameUI_SF.upk"));
    }

    #[test]
    fn wildcards() {
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("a*c", "abc") && wildcard_match("a*c", "ac") && !wildcard_match("a*c", "abd"));
        assert!(wildcard_match("?b?", "abc"));
    }
}
