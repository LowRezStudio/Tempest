//! The game's compiled shaders: `UShaderCache::Load` / `FShaderCache::Load`
//! / `SerializeShaders` / `FMaterialShaderMap::Serialize` /
//! `FUniformExpressionSet::Serialize` (ShaderCache.cpp, MaterialShared.cpp,
//! MaterialUniformExpressions.h) as the 8.2 binary has them, which is the
//! 10897 source at file version 893, and Hi-Rez's `FShaderCodeStorageHirez`
//! (`ShaderCodeStorage-PC-D3D-SM3.bin`): the bytecode of every shader is
//! kept out of the packages, in one file per platform, by shader id.
//!
//! A package's `ShaderCache` export lists its shaders (type and id; the
//! per-type parameter bindings are skipped: the D3D9 bytecode names its
//! constants in its `CTAB`) and one `FMaterialShaderMap` per material and
//! static parameter set: which shader of each type draws it with each
//! vertex factory, and the uniform expressions the engine evaluates on the
//! CPU into the shaders' `Uniform*` constants.
//!
//! The cache is kept as raw bytes when a package is edited; [`copy_maps`]
//! moves material shader maps and their shaders between packages as bytes,
//! rewriting the names in them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tempest_upk::io::{Error, FName, Guid, PackageIndex, Reader, Result};
use tempest_upk::Package;
use tempest_upk::package::read_compressed_chunk;

use crate::material::StaticParameterSet;

// ----- the code storage --------------------------------------------------------------

/// `ShaderCodeStorage-<platform>.bin`: `version, platform, chunk size, count`,
/// an index of `(shader id, chunk, offset in the chunk, size)`, the chunks'
/// `(file offset, stored size)`, then the chunks (LZO, the package chunk
/// layout). A shader's code is a slice of its expanded chunk.
pub struct CodeStorage {
    path: PathBuf,
    data: Vec<u8>,
    index: HashMap<Guid, (u32, u32, u32)>,
    chunks: Vec<(u32, u32)>,
    /// The chunks expanded lately (a material's shaders sit in a few of them).
    expanded: Mutex<Vec<(u32, Arc<Vec<u8>>)>>,
}

impl CodeStorage {
    pub fn open(path: impl AsRef<Path>) -> Result<CodeStorage> {
        let path = path.as_ref().to_path_buf();
        let data = std::fs::read(&path)?;
        let mut r = Reader::new(&data);
        let version = r.u32()?;
        if version != 2 {
            return Err(Error::Format(format!("{}: shader code storage version {version}, expected 2", path.display())));
        }
        let _platform = r.u32()?;
        let _chunk_size = r.u32()?;
        let count = r.u32()? as usize;
        let mut index = HashMap::with_capacity(count);
        for _ in 0..count {
            let id = r.guid()?;
            index.insert(id, (r.u32()?, r.u32()?, r.u32()?));
        }
        let chunks = r.array(|r| Ok((r.u32()?, r.u32()?)))?;
        Ok(CodeStorage { path, data, index, chunks, expanded: Mutex::new(Vec::new()) })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn contains(&self, id: &Guid) -> bool {
        self.index.contains_key(id)
    }

    fn chunk(&self, k: u32) -> Result<Arc<Vec<u8>>> {
        if let Some(c) = self.expanded.lock().ok().and_then(|e| e.iter().find(|(i, _)| *i == k).map(|(_, c)| c.clone())) {
            return Ok(c);
        }
        let (offset, size) = *self.chunks.get(k as usize).ok_or_else(|| Error::Format(format!("shader code chunk {k} is out of range")))?;
        let stored = self.data.get(offset as usize..offset as usize + size as usize).ok_or_else(|| Error::Format(format!("shader code chunk {k} is past the end of the file")))?;
        let chunk = Arc::new(read_compressed_chunk(&mut Reader::new(stored), false)?);
        if let Ok(mut e) = self.expanded.lock() {
            if e.len() >= 24 {
                e.remove(0);
            }
            e.push((k, chunk.clone()));
        }
        Ok(chunk)
    }

    /// The bytecode of shader `id`, when the file has it.
    pub fn code(&self, id: &Guid) -> Result<Option<Vec<u8>>> {
        let Some(&(chunk, offset, size)) = self.index.get(id) else { return Ok(None) };
        let c = self.chunk(chunk)?;
        let code = c.get(offset as usize..offset as usize + size as usize).ok_or_else(|| Error::Format(format!("shader {id} is past the end of its chunk")))?;
        Ok(Some(code.to_vec()))
    }
}

/// The platform's storage files of a cooked folder: the patch file first (it overrides), then the base one.
pub fn open_storages(cooked_dir: &Path, platform: &str) -> Vec<CodeStorage> {
    [format!("ShaderCodeStorage-{platform}-PATCH.bin"), format!("ShaderCodeStorage-{platform}.bin")].iter().filter_map(|f| CodeStorage::open(cooked_dir.join(f)).ok()).collect()
}

// ----- uniform expressions ---------------------------------------------------------------

/// `FMaterialUniformExpression` and its subclasses: what the engine computes
/// per frame for a material's `Uniform*` shader constants.
#[derive(Clone, Debug, PartialEq)]
pub enum UniformExpr {
    Constant { value: [f32; 4], value_type: u8 },
    VectorParameter { name: String, default: [f32; 4] },
    ScalarParameter { name: String, default: f32 },
    /// Index into the material's `UniformExpressionTextures`.
    Texture { index: i32 },
    TextureParameter { name: String, index: i32 },
    FlipBookTextureParameter { index: i32 },
    Time,
    RealTime,
    Sine { x: Box<UniformExpr>, cosine: bool },
    SquareRoot(Box<UniformExpr>),
    Length(Box<UniformExpr>),
    Periodic(Box<UniformExpr>),
    Abs(Box<UniformExpr>),
    Floor(Box<UniformExpr>),
    Ceil(Box<UniformExpr>),
    Frac(Box<UniformExpr>),
    /// `op`: 0 add, 1 subtract, 2 multiply, 3 divide, 4 dot (`EFoldedMathOperation`).
    FoldedMath { a: Box<UniformExpr>, b: Box<UniformExpr>, op: u8 },
    AppendVector { a: Box<UniformExpr>, b: Box<UniformExpr>, components_a: i32 },
    Min(Box<UniformExpr>, Box<UniformExpr>),
    Max(Box<UniformExpr>, Box<UniformExpr>),
    Fmod(Box<UniformExpr>, Box<UniformExpr>),
    Clamp { input: Box<UniformExpr>, min: Box<UniformExpr>, max: Box<UniformExpr> },
}

/// What a material instance sets and the clock: the inputs of [`UniformExpr::eval`].
pub trait UniformInputs {
    fn scalar(&self, name: &str) -> Option<f32>;
    fn vector(&self, name: &str) -> Option<[f32; 4]>;
    /// Game time and real time, in seconds.
    fn time(&self) -> (f32, f32);
}

impl UniformExpr {
    fn read(r: &mut Reader, names: &dyn Fn(FName) -> String) -> Result<UniformExpr> {
        let ty = names(r.fname()?);
        let sub = |r: &mut Reader| -> Result<Box<UniformExpr>> { Ok(Box::new(UniformExpr::read(r, names)?)) };
        let color = |r: &mut Reader| -> Result<[f32; 4]> { Ok([r.f32()?, r.f32()?, r.f32()?, r.f32()?]) };
        Ok(match ty.to_ascii_lowercase().as_str() {
            "fmaterialuniformexpressionconstant" => UniformExpr::Constant { value: color(r)?, value_type: r.u8()? },
            "fmaterialuniformexpressionvectorparameter" => UniformExpr::VectorParameter { name: names(r.fname()?), default: color(r)? },
            "fmaterialuniformexpressionscalarparameter" => UniformExpr::ScalarParameter { name: names(r.fname()?), default: r.f32()? },
            "fmaterialuniformexpressiontexture" => UniformExpr::Texture { index: r.i32()? },
            "fmaterialuniformexpressiontextureparameter" => UniformExpr::TextureParameter { name: names(r.fname()?), index: r.i32()? },
            "fmaterialuniformexpressionflipbooktextureparameter" => UniformExpr::FlipBookTextureParameter { index: r.i32()? },
            "fmaterialuniformexpressiontime" => UniformExpr::Time,
            "fmaterialuniformexpressionrealtime" => UniformExpr::RealTime,
            "fmaterialuniformexpressionsine" => UniformExpr::Sine { x: sub(r)?, cosine: r.i32()? != 0 },
            "fmaterialuniformexpressionsquareroot" => UniformExpr::SquareRoot(sub(r)?),
            "fmaterialuniformexpressionlength" => UniformExpr::Length(sub(r)?),
            "fmaterialuniformexpressionperiodic" => UniformExpr::Periodic(sub(r)?),
            "fmaterialuniformexpressionabs" => UniformExpr::Abs(sub(r)?),
            "fmaterialuniformexpressionfloor" => UniformExpr::Floor(sub(r)?),
            "fmaterialuniformexpressionceil" => UniformExpr::Ceil(sub(r)?),
            "fmaterialuniformexpressionfrac" => UniformExpr::Frac(sub(r)?),
            "fmaterialuniformexpressionfoldedmath" => UniformExpr::FoldedMath { a: sub(r)?, b: sub(r)?, op: r.u8()? },
            "fmaterialuniformexpressionappendvector" => UniformExpr::AppendVector { a: sub(r)?, b: sub(r)?, components_a: r.i32()? },
            "fmaterialuniformexpressionmin" => UniformExpr::Min(sub(r)?, sub(r)?),
            "fmaterialuniformexpressionmax" => UniformExpr::Max(sub(r)?, sub(r)?),
            "fmaterialuniformexpressionfmod" => UniformExpr::Fmod(sub(r)?, sub(r)?),
            "fmaterialuniformexpressionclamp" => UniformExpr::Clamp { input: sub(r)?, min: sub(r)?, max: sub(r)? },
            other => return Err(Error::Format(format!("unknown uniform expression {other}"))),
        })
    }

    /// The expression's value (`GetNumberValue`): scalars fill the red channel like the engine's.
    pub fn eval(&self, inputs: &dyn UniformInputs) -> [f32; 4] {
        let each = |a: [f32; 4], f: &dyn Fn(f32) -> f32| [f(a[0]), f(a[1]), f(a[2]), f(a[3])];
        let both = |a: [f32; 4], b: [f32; 4], f: &dyn Fn(f32, f32) -> f32| [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2]), f(a[3], b[3])];
        match self {
            UniformExpr::Constant { value, .. } => *value,
            UniformExpr::VectorParameter { name, default } => inputs.vector(name).unwrap_or(*default),
            UniformExpr::ScalarParameter { name, default } => {
                let v = inputs.scalar(name).unwrap_or(*default);
                [v, 0.0, 0.0, 0.0]
            }
            UniformExpr::Texture { .. } | UniformExpr::TextureParameter { .. } | UniformExpr::FlipBookTextureParameter { .. } => [0.0; 4],
            UniformExpr::Time => [inputs.time().0, 0.0, 0.0, 0.0],
            UniformExpr::RealTime => [inputs.time().1, 0.0, 0.0, 0.0],
            UniformExpr::Sine { x, cosine } => {
                let v = x.eval(inputs)[0];
                [if *cosine { v.cos() } else { v.sin() }, 0.0, 0.0, 0.0]
            }
            UniformExpr::SquareRoot(x) => [x.eval(inputs)[0].max(0.0).sqrt(), 0.0, 0.0, 0.0],
            UniformExpr::Length(x) => {
                let v = x.eval(inputs);
                [(v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + v[3] * v[3]).sqrt(), 0.0, 0.0, 0.0]
            }
            UniformExpr::Periodic(x) => each(x.eval(inputs), &|v| v - v.floor()),
            UniformExpr::Abs(x) => each(x.eval(inputs), &f32::abs),
            UniformExpr::Floor(x) => each(x.eval(inputs), &f32::floor),
            UniformExpr::Ceil(x) => each(x.eval(inputs), &f32::ceil),
            UniformExpr::Frac(x) => each(x.eval(inputs), &|v| v - v.floor()),
            UniformExpr::FoldedMath { a, b, op } => {
                let (a, b) = (a.eval(inputs), b.eval(inputs));
                match op {
                    0 => both(a, b, &|x, y| x + y),
                    1 => both(a, b, &|x, y| x - y),
                    2 => both(a, b, &|x, y| x * y),
                    3 => both(a, b, &|x, y| x / y),
                    _ => [a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3], 0.0, 0.0, 0.0],
                }
            }
            UniformExpr::AppendVector { a, b, components_a } => {
                let (a, b) = (a.eval(inputs), b.eval(inputs));
                let n = (*components_a).clamp(0, 4) as usize;
                let mut out = [0.0; 4];
                for (k, o) in out.iter_mut().enumerate() {
                    *o = if k < n { a[k] } else { b[k - n] };
                }
                out
            }
            UniformExpr::Min(a, b) => both(a.eval(inputs), b.eval(inputs), &f32::min),
            UniformExpr::Max(a, b) => both(a.eval(inputs), b.eval(inputs), &f32::max),
            UniformExpr::Fmod(a, b) => both(a.eval(inputs), b.eval(inputs), &|x, y| x % y),
            UniformExpr::Clamp { input, min, max } => {
                let (v, lo, hi) = (input.eval(inputs), min.eval(inputs), max.eval(inputs));
                [v[0].max(lo[0]).min(hi[0]), v[1].max(lo[1]).min(hi[1]), v[2].max(lo[2]).min(hi[2]), v[3].max(lo[3]).min(hi[3])]
            }
        }
    }

    /// The expression as JSON (`{"op": …}`), for a client that evaluates it each frame with [`UniformExpr::from_json`].
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        let one = |op: &str, x: &UniformExpr| json!({ "op": op, "x": x.to_json() });
        let two = |op: &str, a: &UniformExpr, b: &UniformExpr| json!({ "op": op, "a": a.to_json(), "b": b.to_json() });
        match self {
            UniformExpr::Constant { value, .. } => json!({ "op": "constant", "value": value }),
            UniformExpr::VectorParameter { name, default } => json!({ "op": "vector", "name": name, "default": default }),
            UniformExpr::ScalarParameter { name, default } => json!({ "op": "scalar", "name": name, "default": default }),
            UniformExpr::Texture { index } => json!({ "op": "texture", "index": index }),
            UniformExpr::TextureParameter { name, index } => json!({ "op": "textureParameter", "name": name, "index": index }),
            UniformExpr::FlipBookTextureParameter { index } => json!({ "op": "flipBook", "index": index }),
            UniformExpr::Time => json!({ "op": "time" }),
            UniformExpr::RealTime => json!({ "op": "realTime" }),
            UniformExpr::Sine { x, cosine } => json!({ "op": if *cosine { "cos" } else { "sin" }, "x": x.to_json() }),
            UniformExpr::SquareRoot(x) => one("sqrt", x),
            UniformExpr::Length(x) => one("length", x),
            UniformExpr::Periodic(x) => one("periodic", x),
            UniformExpr::Abs(x) => one("abs", x),
            UniformExpr::Floor(x) => one("floor", x),
            UniformExpr::Ceil(x) => one("ceil", x),
            UniformExpr::Frac(x) => one("frac", x),
            UniformExpr::FoldedMath { a, b, op } => two(["add", "sub", "mul", "div", "dot"].get(*op as usize).copied().unwrap_or("dot"), a, b),
            UniformExpr::AppendVector { a, b, components_a } => json!({ "op": "append", "a": a.to_json(), "b": b.to_json(), "components": components_a }),
            UniformExpr::Min(a, b) => two("min", a, b),
            UniformExpr::Max(a, b) => two("max", a, b),
            UniformExpr::Fmod(a, b) => two("fmod", a, b),
            UniformExpr::Clamp { input, min, max } => json!({ "op": "clamp", "x": input.to_json(), "min": min.to_json(), "max": max.to_json() }),
        }
    }

    /// Read [`UniformExpr::to_json`] back (`None` on anything else).
    pub fn from_json(j: &serde_json::Value) -> Option<UniformExpr> {
        let sub = |k: &str| UniformExpr::from_json(&j[k]).map(Box::new);
        let v4 = |k: &str| -> Option<[f32; 4]> {
            let a = j[k].as_array()?;
            Some([0, 1, 2, 3].map(|i| a.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32))
        };
        let name = || j["name"].as_str().map(str::to_string);
        let index = || j["index"].as_i64().unwrap_or(0) as i32;
        let fold = |op: u8| Some(UniformExpr::FoldedMath { a: sub("a")?, b: sub("b")?, op });
        Some(match j["op"].as_str()? {
            "constant" => UniformExpr::Constant { value: v4("value")?, value_type: 4 },
            "vector" => UniformExpr::VectorParameter { name: name()?, default: v4("default")? },
            "scalar" => UniformExpr::ScalarParameter { name: name()?, default: j["default"].as_f64()? as f32 },
            "texture" => UniformExpr::Texture { index: index() },
            "textureParameter" => UniformExpr::TextureParameter { name: name()?, index: index() },
            "flipBook" => UniformExpr::FlipBookTextureParameter { index: index() },
            "time" => UniformExpr::Time,
            "realTime" => UniformExpr::RealTime,
            "sin" => UniformExpr::Sine { x: sub("x")?, cosine: false },
            "cos" => UniformExpr::Sine { x: sub("x")?, cosine: true },
            "sqrt" => UniformExpr::SquareRoot(sub("x")?),
            "length" => UniformExpr::Length(sub("x")?),
            "periodic" => UniformExpr::Periodic(sub("x")?),
            "abs" => UniformExpr::Abs(sub("x")?),
            "floor" => UniformExpr::Floor(sub("x")?),
            "ceil" => UniformExpr::Ceil(sub("x")?),
            "frac" => UniformExpr::Frac(sub("x")?),
            "add" => fold(0)?,
            "sub" => fold(1)?,
            "mul" => fold(2)?,
            "div" => fold(3)?,
            "dot" => fold(4)?,
            "append" => UniformExpr::AppendVector { a: sub("a")?, b: sub("b")?, components_a: j["components"].as_i64().unwrap_or(0) as i32 },
            "min" => UniformExpr::Min(sub("a")?, sub("b")?),
            "max" => UniformExpr::Max(sub("a")?, sub("b")?),
            "fmod" => UniformExpr::Fmod(sub("a")?, sub("b")?),
            "clamp" => UniformExpr::Clamp { input: sub("x")?, min: sub("min")?, max: sub("max")? },
            _ => return None,
        })
    }

    /// Whether the value changes with the clock.
    pub fn uses_time(&self) -> bool {
        match self {
            UniformExpr::Time | UniformExpr::RealTime => true,
            UniformExpr::Sine { x, .. } | UniformExpr::SquareRoot(x) | UniformExpr::Length(x) | UniformExpr::Periodic(x) | UniformExpr::Abs(x) | UniformExpr::Floor(x) | UniformExpr::Ceil(x) | UniformExpr::Frac(x) => x.uses_time(),
            UniformExpr::FoldedMath { a, b, .. } | UniformExpr::AppendVector { a, b, .. } | UniformExpr::Min(a, b) | UniformExpr::Max(a, b) | UniformExpr::Fmod(a, b) => a.uses_time() || b.uses_time(),
            UniformExpr::Clamp { input, min, max } => input.uses_time() || min.uses_time() || max.uses_time(),
            _ => false,
        }
    }

    /// The texture a texture expression names: its parameter (a material instance may set it) and its index in the material's texture list.
    pub fn texture(&self) -> Option<(Option<&str>, i32)> {
        match self {
            UniformExpr::Texture { index } | UniformExpr::FlipBookTextureParameter { index } => Some((None, *index)),
            UniformExpr::TextureParameter { name, index } => Some((Some(name), *index)),
            _ => None,
        }
    }
}

/// `FShaderFrequencyUniformExpressions`: the expressions of one shader stage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrequencyExpressions {
    pub vectors: Vec<UniformExpr>,
    pub scalars: Vec<UniformExpr>,
    pub textures_2d: Vec<UniformExpr>,
}

impl FrequencyExpressions {
    fn read(r: &mut Reader, names: &dyn Fn(FName) -> String) -> Result<FrequencyExpressions> {
        let list = |r: &mut Reader| r.array(|r| UniformExpr::read(r, names));
        Ok(FrequencyExpressions { vectors: list(r)?, scalars: list(r)?, textures_2d: list(r)? })
    }
}

/// `FUniformExpressionSet`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UniformExpressionSet {
    pub pixel: FrequencyExpressions,
    pub cube_textures: Vec<UniformExpr>,
    pub vertex: FrequencyExpressions,
    pub hull: FrequencyExpressions,
    pub domain: FrequencyExpressions,
}

// ----- the cache of a package -----------------------------------------------------------

/// `TShaderMap`: shader type name → shader id.
pub type ShaderMap = Vec<(String, Guid)>;

/// `FMeshMaterialShaderMap`: the shaders drawing the material with one vertex factory.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshShaderMap {
    pub vertex_factory: String,
    pub shaders: ShaderMap,
}

/// `FMaterialShaderMap`: a material (and static parameter set) compiled for a platform.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialShaderMap {
    /// The key it is stored under (the material's id is its `base_material_id`).
    pub key: StaticParameterSet,
    pub shaders: ShaderMap,
    pub mesh_maps: Vec<MeshShaderMap>,
    pub material_id: Guid,
    pub friendly_name: String,
    pub static_parameters: StaticParameterSet,
    pub uniforms: UniformExpressionSet,
    pub platform: i32,
}

impl MaterialShaderMap {
    /// The shader of type `shader_type` for `vertex_factory` (names as the engine has them, case-insensitive).
    pub fn mesh_shader(&self, vertex_factory: &str, shader_type: &str) -> Option<Guid> {
        self.mesh_maps.iter().find(|m| m.vertex_factory.eq_ignore_ascii_case(vertex_factory))?.shaders.iter().find(|(t, _)| t.eq_ignore_ascii_case(shader_type)).map(|(_, id)| *id)
    }
}

/// One shader the cache lists.
#[derive(Clone, Debug, PartialEq)]
pub struct CachedShader {
    pub type_name: String,
    pub id: Guid,
    /// `EShaderFrequency`: 0 vertex, 1 hull, 2 domain, 3 pixel, 4 geometry, 5 compute.
    pub frequency: u8,
    /// `EShaderPlatform` (0: PC Direct3D 9 shader model 3).
    pub platform: u8,
    pub parameter_map_crc: u32,
    pub num_instructions: u32,
    /// The bytecode, when the record carries it (the game's own records
    /// are empty: their code is in the code storage, by id).
    pub code: Vec<u8>,
    /// What the shader type serialises after `FShader::Serialize`: its
    /// parameters (`FShaderParameter` BaseIndex, NumBytes, BufferIndex;
    /// `FShaderResourceParameter` BaseIndex, NumResources, SamplerIndex; 3
    /// `u16`s each) in the type's own order, with whatever else it keeps.
    pub parameters: Vec<u8>,
}

/// A `ShaderCache` export.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShaderCache {
    pub priority: i32,
    pub platform: u8,
    pub shaders: Vec<CachedShader>,
    pub material_maps: Vec<MaterialShaderMap>,
}

fn read_shader_map(r: &mut Reader, names: &dyn Fn(FName) -> String) -> Result<ShaderMap> {
    r.array(|r| {
        // `TMap<FShaderType*, TRefCountPtr<FShader>>`: the type, then the shader as its id and type.
        let ty = names(r.fname()?);
        let id = r.guid()?;
        let _ty_again = r.fname()?;
        Ok((ty, id))
    })
}

/// `-skip` when the stored offset is not positive: it is then relative to the position after it.
fn skip_target(r: &mut Reader) -> Result<usize> {
    let skip = r.i32()?;
    Ok(if skip <= 0 { (r.pos() as i64 - skip as i64) as usize } else { skip as usize })
}

/// One entry of a cache (a shader or a material shader map) in the export's payload.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    /// Where its names are (positions in the payload).
    pub names: Vec<usize>,
    /// Its skip offset is relative, so its bytes can sit anywhere.
    pub relative: bool,
    /// For a shader: where its type's parameters start.
    pub parameters: usize,
    /// For a shader: where its inline code (a length, the bytes) is.
    pub code: usize,
}

/// Where the parts of a cache are in its export's payload (one span per
/// shader and per material shader map, in the cache's order).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// The position of the shader count, and of the material shader map count.
    pub shader_count: usize,
    pub map_count: usize,
    pub shaders: Vec<Span>,
    pub maps: Vec<Span>,
}

/// Where a mesh shader's parameters name a vertex factory type
/// (`FVertexFactoryParameterRef`: the type's name, the hash of its source,
/// a skip offset, the factory's own parameters). Where it sits depends on
/// the shader type, so it is recognised: a name of a vertex factory, a
/// hash and an offset that ends inside the parameters. In every
/// package of the game these and the names `FShader` stores are all that
/// differs between two copies of a shader.
fn vertex_factory_refs(parameters: &[u8], pkg: &Package) -> Vec<usize> {
    const REF: usize = 8 + 20 + 4;
    let mut out = Vec::new();
    let mut at = 0;
    while at + REF <= parameters.len() {
        let u = |k: usize| u32::from_le_bytes(parameters[k..k + 4].try_into().unwrap());
        // The landscape decal factory keeps a 1 before the offset.
        let ends = |k: usize| parameters.get(k..k + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap())).is_some_and(|skip| skip <= 0 && k + 4 + (-(skip as i64)) as usize <= parameters.len());
        // (Zeros pass for an offset, and parameters are small numbers: what
        // tells a reference is its SHA-1, 20 bytes with hardly a zero.)
        let hashed = parameters[at + 8..at + 28].iter().filter(|&&b| b != 0).count() >= 16;
        let found = u(at + 4) == 0 && hashed && (ends(at + 28) || u(at + 28) == 1 && ends(at + 32)) && pkg.names.get(u(at) as usize).is_some_and(|n| n.name.to_ascii_lowercase().contains("vertexfactory"));
        if found {
            out.push(at);
            at += REF;
        } else {
            at += 1;
        }
    }
    out
}

/// A cache as an object's native data: its bytes as they are, and where the
/// names in them are (the ones the cache's reader reads, and each mesh
/// shader's vertex factory inside its parameters). Names are all a cache
/// holds of its package, so renaming these moves it to another one.
#[derive(Clone, Debug, PartialEq)]
pub struct CacheData {
    pub data: Vec<u8>,
    /// Positions in `data` of every name (an index and a number), ascending.
    pub names: Vec<usize>,
    pub platform: u8,
    pub shaders: usize,
    pub maps: usize,
}

impl CacheData {
    /// `data` is the cache without the export's NetIndex and property list.
    pub fn read(data: &[u8], pkg: &Package) -> Result<CacheData> {
        let mut r = Reader::new(data);
        let (cache, layout) = ShaderCache::read_laid(&mut r, &|n| pkg.fname_to_string(n))?;
        let mut names = Vec::new();
        for s in &layout.shaders {
            names.extend(&s.names);
            names.extend(vertex_factory_refs(&data[s.parameters..s.end], pkg).into_iter().map(|at| s.parameters + at));
        }
        for m in &layout.maps {
            names.extend(&m.names);
        }
        names.sort_unstable();
        names.dedup();
        for &at in &names {
            let index = data.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
            if !index.is_some_and(|i| (i as usize) < pkg.names.len()) || at + 8 > data.len() {
                return Err(Error::Format(format!("shader cache: the name at {at} is not one of the package's")));
            }
        }
        Ok(CacheData { data: data.to_vec(), names, platform: cache.platform, shaders: cache.shaders.len(), maps: cache.material_maps.len() })
    }

    /// Hands every name to `f` and stores what it made of it.
    pub fn each_name(&mut self, f: &mut dyn FnMut(&mut FName)) {
        for &at in &self.names {
            let u = |k: usize| u32::from_le_bytes(self.data[k..k + 4].try_into().unwrap());
            let mut n = FName { index: u(at), number: u(at + 4) };
            f(&mut n);
            self.data[at..at + 4].copy_from_slice(&n.index.to_le_bytes());
            self.data[at + 4..at + 8].copy_from_slice(&n.number.to_le_bytes());
        }
    }
}

/// A static parameter set as compared across packages: the base material
/// and every switch, mask and normal setting by name (lower case).
pub type MapKey = (Guid, Vec<(String, i32)>);

pub fn map_key(set: &StaticParameterSet, pkg: &Package) -> MapKey {
    let name = |n| pkg.fname_to_string(n).to_ascii_lowercase();
    let mut params: Vec<(String, i32)> = set.static_switch_parameters.iter().map(|p| (name(p.name), p.value)).collect();
    params.extend(set.static_component_mask_parameters.iter().map(|p| (format!("{}#mask", name(p.name)), p.r | p.g << 1 | p.b << 2 | p.a << 3)));
    params.extend(set.normal_parameters.iter().map(|p| (format!("{}#normal", name(p.name)), p.compression_settings as i32)));
    params.sort();
    (set.base_material_id, params)
}

/// The cache exports of a package: `(export, platform)`.
pub fn cache_exports(pkg: &Package) -> Vec<(usize, u8)> {
    (0..pkg.exports.len()).filter(|&i| pkg.class_name_is(PackageIndex::export(i), "ShaderCache")).filter_map(|i| Some((i, *pkg.export_data.get(i)?.get(PAYLOAD + 4)?))).collect()
}

/// What precedes the cache in its export: the NetIndex and the `None` that ends its (empty) property list.
const PAYLOAD: usize = 12;

fn read_export(pkg: &Package, i: usize) -> Result<(ShaderCache, Layout)> {
    let data = pkg.export_data.get(i).map(|d| d.as_slice()).unwrap_or_default();
    let mut r = Reader::new(data);
    r.seek(PAYLOAD.min(data.len()));
    ShaderCache::read_laid(&mut r, &|n| pkg.fname_to_string(n))
}

/// `bytes` of `src` with the names at `names` (positions in `bytes`) made names of `dst`.
fn renamed(bytes: &[u8], names: impl Iterator<Item = usize>, src: &Package, dst: &mut Package) -> Result<Vec<u8>> {
    let mut out = bytes.to_vec();
    for at in names {
        let index = u32::from_le_bytes(out.get(at..at + 4).ok_or_else(|| Error::Format("shader cache: a name is out of its entry".into()))?.try_into().unwrap());
        let text = src.names.get(index as usize).ok_or_else(|| Error::Format(format!("shader cache: no name {index}")))?.name.clone();
        out[at..at + 4].copy_from_slice(&dst.intern_name(&text).to_le_bytes());
    }
    Ok(out)
}

/// What [`copy_maps`] brought over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Copied {
    pub maps: usize,
    pub shaders: usize,
}

/// Copy the material shader maps `want` picks from cache export `src_i` of
/// `src` into the cache of the same platform of `dst` (made when `dst` has
/// none), with the shaders they list. Maps and shaders `dst` already has
/// (same key, same shader id) are left alone. Returns the cache export of
/// `dst` that changed and what was added, or `None` when nothing was.
///
/// Entries are moved as bytes: their offsets are relative, and the names in
/// them (shader and vertex factory types, parameter names, expression types)
/// are rewritten for `dst`'s name table. The bytecode itself is in the
/// game's code storage, by shader id.
pub fn copy_maps(dst: &mut Package, src: &Package, src_i: usize, want: &dyn Fn(&MaterialShaderMap) -> bool) -> Result<Option<(usize, Copied)>> {
    let (cache, layout) = read_export(src, src_i)?;
    let sdata = &src.export_data[src_i];
    let existing = cache_exports(dst).into_iter().find(|&(_, p)| p == cache.platform).map(|(i, _)| i);
    let (have_maps, have_shaders): (Vec<MapKey>, std::collections::HashSet<Guid>) = match existing {
        Some(i) => {
            let (c, l) = read_export(dst, i)?;
            if l.shaders.iter().chain(&l.maps).any(|s| !s.relative) {
                return Err(Error::Format("this package's shader cache has absolute offsets (not handled)".into()));
            }
            (c.material_maps.iter().map(|m| map_key(&m.key, dst)).collect(), c.shaders.iter().map(|s| s.id).collect())
        }
        None => Default::default(),
    };
    let mut picked: Vec<usize> = Vec::new();
    let mut picked_keys: Vec<MapKey> = Vec::new();
    for (k, m) in cache.material_maps.iter().enumerate() {
        let key = map_key(&m.key, src);
        if want(m) && !have_maps.contains(&key) && !picked_keys.contains(&key) {
            picked.push(k);
            picked_keys.push(key);
        }
    }
    if picked.is_empty() {
        return Ok(None);
    }
    // The shaders of those maps, each with the vertex factory it was compiled for.
    let mut needed: Vec<(Guid, Option<&str>)> = Vec::new();
    for &k in &picked {
        let m = &cache.material_maps[k];
        let all = m.shaders.iter().map(|(_, id)| (*id, None)).chain(m.mesh_maps.iter().flat_map(|mm| mm.shaders.iter().map(|(_, id)| (*id, Some(mm.vertex_factory.as_str())))));
        for (id, vf) in all {
            if !have_shaders.contains(&id) && !needed.iter().any(|n| n.0 == id) {
                needed.push((id, vf));
            }
        }
    }
    let by_id: HashMap<Guid, usize> = cache.shaders.iter().enumerate().map(|(k, s)| (s.id, k)).collect();
    let mut new_shaders: Vec<u8> = Vec::new();
    let mut added_shaders = 0usize;
    for (id, vf) in &needed {
        // A map may list a shader its cache does not hold (it is in another loaded package's, then): nothing to bring.
        let Some(&k) = by_id.get(id) else { continue };
        let sp = &layout.shaders[k];
        if !sp.relative {
            return Err(Error::Format(format!("shader {id}: its offset is absolute (not handled)")));
        }
        let mut names: Vec<usize> = sp.names.iter().map(|n| n - sp.start).collect();
        if vf.is_some() {
            names.extend(vertex_factory_refs(&sdata[sp.parameters..sp.end], src).into_iter().map(|at| sp.parameters - sp.start + at));
        }
        new_shaders.extend(renamed(&sdata[sp.start..sp.end], names.into_iter(), src, dst)?);
        added_shaders += 1;
    }
    let mut new_maps: Vec<u8> = Vec::new();
    for &k in &picked {
        let sp = &layout.maps[k];
        if !sp.relative {
            return Err(Error::Format(format!("material shader map {}: its offset is absolute (not handled)", cache.material_maps[k].friendly_name)));
        }
        new_maps.extend(renamed(&sdata[sp.start..sp.end], sp.names.iter().map(|n| n - sp.start), src, dst)?);
    }
    let di = match existing {
        Some(i) => i,
        None => new_cache_export(dst, src, src_i, &cache)?,
    };
    let (dcache, dlayout) = read_export(dst, di)?;
    let old = &dst.export_data[di];
    let shaders_end = dlayout.map_count;
    let maps_end = dlayout.maps.last().map(|m| m.end).unwrap_or(dlayout.map_count + 4);
    let mut out = Vec::with_capacity(old.len() + new_shaders.len() + new_maps.len());
    out.extend_from_slice(&old[..dlayout.shader_count]);
    out.extend_from_slice(&((dcache.shaders.len() + added_shaders) as i32).to_le_bytes());
    out.extend_from_slice(&old[dlayout.shader_count + 4..shaders_end]);
    out.extend_from_slice(&new_shaders);
    out.extend_from_slice(&((dcache.material_maps.len() + picked.len()) as i32).to_le_bytes());
    out.extend_from_slice(&old[dlayout.map_count + 4..maps_end]);
    out.extend_from_slice(&new_maps);
    out.extend_from_slice(&old[maps_end..]);
    dst.set_export_data(di, out);
    Ok(Some((di, Copied { maps: picked.len(), shaders: added_shaders })))
}

/// A shader made from another: `of`'s record with a new id and its own bytecode.
#[derive(Clone, Debug, PartialEq)]
pub struct NewShader {
    pub of: Guid,
    pub id: Guid,
    pub code: Vec<u8>,
    pub num_instructions: u32,
}

fn put_guid(data: &mut [u8], at: usize, g: &Guid) {
    for (k, v) in [g.a, g.b, g.c, g.d].into_iter().enumerate() {
        data[at + 4 * k..at + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// Where the ids of a material shader map are: its shaders' (with the id), its material's and its second static parameter set's base.
#[allow(clippy::type_complexity)]
fn map_ids(data: &[u8], span: &Span) -> Result<(Vec<(usize, Guid)>, usize, usize)> {
    let mut r = Reader::new(data);
    r.seek(span.start);
    StaticParameterSet::read(&mut r)?;
    r.take(12)?;
    let mut shaders = Vec::new();
    let mut list = |r: &mut Reader| -> Result<()> {
        for _ in 0..r.i32()?.max(0) {
            r.fname()?;
            shaders.push((r.pos(), r.guid()?));
            r.fname()?;
        }
        Ok(())
    };
    list(&mut r)?;
    for _ in 0..r.i32()?.max(0) {
        list(&mut r)?;
        r.fname()?;
    }
    let material = r.pos();
    r.guid()?;
    r.fstring()?;
    Ok((shaders, material, r.pos()))
}

/// In cache export `i` of `pkg`: a copy of every material shader map of the
/// base materials `rebase` knows, under the base it gives, with the shaders
/// in `shaders` in place of the ones they are made from. The new shaders'
/// records carry their bytecode (the game asks its code storage only for a
/// record without code); everything else about them is their model's.
/// Returns what was added.
pub fn derive_maps(pkg: &mut Package, i: usize, rebase: &HashMap<Guid, Guid>, shaders: &[NewShader]) -> Result<Copied> {
    let (cache, layout) = read_export(pkg, i)?;
    let data = pkg.export_data[i].clone();
    if layout.shaders.iter().chain(&layout.maps).any(|s| !s.relative) {
        return Err(Error::Format("this package's shader cache has absolute offsets (not handled)".into()));
    }
    let by_id: HashMap<Guid, usize> = cache.shaders.iter().enumerate().map(|(k, s)| (s.id, k)).collect();
    let mut new_maps: Vec<u8> = Vec::new();
    let mut used: Vec<&NewShader> = Vec::new();
    let mut maps = 0;
    for (m, sp) in cache.material_maps.iter().zip(&layout.maps) {
        if !rebase.contains_key(&m.key.base_material_id) && !rebase.contains_key(&m.material_id) {
            continue;
        }
        let mut bytes = data[sp.start..sp.end].to_vec();
        let (refs, material, statics) = map_ids(&data, sp)?;
        for (at, id) in [(sp.start, m.key.base_material_id), (material, m.material_id), (statics, m.static_parameters.base_material_id)] {
            if let Some(new) = rebase.get(&id) {
                put_guid(&mut bytes, at - sp.start, new);
            }
        }
        for (at, id) in refs {
            // A shader whose record is in another package's cache keeps its code there.
            if let Some(new) = shaders.iter().find(|n| n.of == id && by_id.contains_key(&id)) {
                put_guid(&mut bytes, at - sp.start, &new.id);
                if !used.iter().any(|u| u.id == new.id) {
                    used.push(new);
                }
            }
        }
        new_maps.extend(bytes);
        maps += 1;
    }
    if maps == 0 {
        return Ok(Copied::default());
    }
    let mut new_shaders: Vec<u8> = Vec::new();
    let mut added = 0;
    for new in used {
        if by_id.contains_key(&new.id) {
            continue;
        }
        let sp = &layout.shaders[by_id[&new.of]];
        // type, id, hash, skip offset | … | code | crc, id, type, hash, instructions | parameters
        let skip = sp.start + 44;
        let code_end = sp.code + 4 + cache.shaders[by_id[&new.of]].code.len();
        let mut rec = data[sp.start..skip].to_vec();
        put_guid(&mut rec, 8, &new.id);
        let mut body = data[skip + 4..sp.code].to_vec();
        body.extend_from_slice(&(new.code.len() as i32).to_le_bytes());
        body.extend_from_slice(&new.code);
        let after = body.len();
        body.extend_from_slice(&data[code_end..sp.end]);
        put_guid(&mut body, after + 4, &new.id);
        body[after + 48..after + 52].copy_from_slice(&new.num_instructions.to_le_bytes());
        rec.extend_from_slice(&(-(body.len() as i32)).to_le_bytes());
        rec.extend(body);
        new_shaders.extend(rec);
        added += 1;
    }
    let maps_end = layout.maps.last().map(|m| m.end).unwrap_or(layout.map_count + 4);
    let mut out = Vec::with_capacity(data.len() + new_shaders.len() + new_maps.len());
    out.extend_from_slice(&data[..layout.shader_count]);
    out.extend_from_slice(&((cache.shaders.len() + added) as i32).to_le_bytes());
    out.extend_from_slice(&data[layout.shader_count + 4..layout.map_count]);
    out.extend_from_slice(&new_shaders);
    out.extend_from_slice(&((cache.material_maps.len() + maps) as i32).to_le_bytes());
    out.extend_from_slice(&data[layout.map_count + 4..maps_end]);
    out.extend_from_slice(&new_maps);
    out.extend_from_slice(&data[maps_end..]);
    pkg.set_export_data(i, out);
    Ok(Copied { maps, shaders: added })
}

/// An empty cache in `dst` for the platform of cache export `src_i` of `src`, named and placed like it.
fn new_cache_export(dst: &mut Package, src: &Package, src_i: usize, cache: &ShaderCache) -> Result<usize> {
    let e = &src.exports[src_i];
    // The Direct3D 11 cache sits inside the Direct3D 9 one.
    let outer = match e.outer.export_index() {
        Some(o) if src.class_name_is(e.outer, "ShaderCache") => {
            let platform = *src.export_data.get(o).and_then(|d| d.get(PAYLOAD + 4)).ok_or_else(|| Error::Format("the shader cache's outer is empty".into()))?;
            let (parent, _) = cache_exports(dst).into_iter().find(|&(_, p)| p == platform).ok_or_else(|| Error::Format("this package has no shader cache to put the other platform's in".into()))?;
            PackageIndex::export(parent)
        }
        _ => PackageIndex::NONE,
    };
    let engine = dst.add_import("Core", "Package", PackageIndex::NONE, "Engine");
    let class = dst.add_import("Core", "Class", engine, "ShaderCache");
    let object_name = dst.intern_fname(&src.object_name(PackageIndex::export(src_i)));
    let none = dst.intern_name("None");
    let mut data = Vec::new();
    data.extend_from_slice(&(-1i32).to_le_bytes());
    data.extend_from_slice(&none.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&cache.priority.to_le_bytes());
    data.push(cache.platform);
    // No compressed code caches, no shaders, no maps.
    data.extend_from_slice(&[0u8; 12]);
    let export = tempest_upk::package::ObjectExport { class, outer, object_name, object_flags: e.object_flags, export_flags: e.export_flags, generation_net_object_count: e.generation_net_object_count.clone(), package_flags: e.package_flags, ..Default::default() };
    Ok(dst.add_export(export, data).export_index().unwrap())
}

impl ShaderCache {
    /// Read the native part of a `ShaderCache` export (what follows its properties); `names` resolves the package's names.
    ///
    /// The offsets stored in a cooked package are relative, so the payload reads from wherever it sits.
    pub fn read(r: &mut Reader, names: &dyn Fn(FName) -> String) -> Result<ShaderCache> {
        Ok(Self::read_laid(r, names)?.0)
    }

    /// [`ShaderCache::read`], with where every entry was read from.
    pub fn read_laid(r: &mut Reader, names: &dyn Fn(FName) -> String) -> Result<(ShaderCache, Layout)> {
        let mut layout = Layout::default();
        r.log_names();
        let priority = r.i32()?;
        let platform = r.u8()?;
        // `FCompressedShaderCodeCache`: a map by shader type, empty with the code storage.
        let compressed = r.i32()?;
        if compressed != 0 {
            return Err(Error::Format(format!("the shader cache holds {compressed} compressed code caches (not handled)")));
        }
        layout.shader_count = r.pos();
        let count = r.i32()?.max(0) as usize;
        let mut shaders = Vec::with_capacity(count);
        for _ in 0..count {
            r.take_names();
            let start = r.pos();
            let type_name = names(r.fname()?);
            let id = r.guid()?;
            r.take(20)?; // FSHAHash, zeroed by the cooker
            let relative = r.data()[r.pos()..].get(..4).is_some_and(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) <= 0);
            let end = skip_target(r)?;
            // `FShader::Serialize`: what every shader stores; its type's parameters follow and are skipped.
            let _serializations = r.array(|r| r.u16())?;
            let platform = r.u8()?;
            let frequency = r.u8()?;
            let code_at = r.pos();
            let code = r.i32()?.max(0) as usize;
            let code = r.take(code)?.to_vec();
            let parameter_map_crc = r.u32()?;
            let _id = r.guid()?;
            let _type = r.fname()?;
            r.take(20)?;
            let num_instructions = r.u32()?;
            if end < r.pos() || end > r.data().len() {
                return Err(Error::Format(format!("shader {type_name} {id}: its skip offset {end} is out of range")));
            }
            let parameters = r.data()[r.pos()..end].to_vec();
            layout.shaders.push(Span { start, end, names: r.take_names(), relative, parameters: r.pos(), code: code_at });
            r.seek(end);
            shaders.push(CachedShader { type_name, id, frequency, platform, parameter_map_crc, num_instructions, code, parameters });
        }
        layout.map_count = r.pos();
        let count = r.i32()?.max(0) as usize;
        let mut material_maps = Vec::with_capacity(count);
        for _ in 0..count {
            r.take_names();
            let start = r.pos();
            let key = StaticParameterSet::read(r)?;
            let _version = r.i32()?;
            let _licensee_version = r.i32()?;
            let relative = r.data()[r.pos()..].get(..4).is_some_and(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) <= 0);
            let end = skip_target(r)?;
            let shaders = read_shader_map(r, names)?;
            let mesh_maps = r.array(|r| {
                let shaders = read_shader_map(r, names)?;
                Ok(MeshShaderMap { vertex_factory: names(r.fname()?), shaders })
            })?;
            let material_id = r.guid()?;
            let friendly_name = r.fstring()?;
            let static_parameters = StaticParameterSet::read(r)?;
            let uniforms = UniformExpressionSet {
                pixel: FrequencyExpressions::read(r, names)?,
                cube_textures: r.array(|r| UniformExpr::read(r, names))?,
                vertex: FrequencyExpressions::read(r, names)?,
                hull: FrequencyExpressions::read(r, names)?,
                domain: FrequencyExpressions::read(r, names)?,
            };
            let platform = r.i32()?;
            if r.pos() != end {
                return Err(Error::Format(format!("material shader map {friendly_name}: read to {} of {end}", r.pos())));
            }
            layout.maps.push(Span { start, end, names: r.take_names(), relative, parameters: 0, code: 0 });
            material_maps.push(MaterialShaderMap { key, shaders, mesh_maps, material_id, friendly_name, static_parameters, uniforms, platform });
        }
        Ok((ShaderCache { priority, platform, shaders, material_maps }, layout))
    }

    /// The shader maps of the material with resource id `id` (one per static parameter set of its instances).
    pub fn maps_of(&self, id: &Guid) -> impl Iterator<Item = &MaterialShaderMap> {
        let id = *id;
        self.material_maps.iter().filter(move |m| m.key.base_material_id == id)
    }
}

/// The shader caches of a package (`SeekFreeShaderCache` exports, one per platform), parsed.
pub fn package_caches(pkg: &tempest_upk::Package) -> Vec<Result<ShaderCache>> {
    let none = pkg.names.iter().position(|n| n.name.eq_ignore_ascii_case("None")).unwrap_or(usize::MAX) as u32;
    (0..pkg.exports.len())
        .filter(|&i| pkg.class_name_is(tempest_upk::io::PackageIndex::export(i), "ShaderCache"))
        .map(|i| {
            let data = pkg.export_data.get(i).map(|d| d.as_slice()).unwrap_or_default();
            let mut r = Reader::new(data);
            let _net_index = r.i32()?;
            // The class has no properties: the tagged list is its `None` end marker.
            let end = r.fname()?;
            if end.index != none {
                return Err(Error::Format("the shader cache has properties (not handled)".into()));
            }
            ShaderCache::read(&mut r, &|n| pkg.fname_to_string(n))
        })
        .collect()
}

#[cfg(test)]
mod sweep {
    use super::*;

    /// A shader seen in an earlier package: its record, where its names are, that package's names.
    type Seen = (Vec<u8>, Vec<usize>, Vec<String>);

    /// What [`copy_maps`] relies on, over a folder of packages: every skip
    /// offset is relative, and two records of one shader differ only in
    /// their names.
    /// `TEMPEST_SWEEP=<cooked dir> [TEMPEST_SWEEP_N=<packages>] cargo test --release sweep -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn shader_records_across_packages() {
        let dir = std::env::var("TEMPEST_SWEEP").unwrap();
        let limit: usize = std::env::var("TEMPEST_SWEEP_N").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
        let mut seen: HashMap<Guid, Seen> = HashMap::new();
        let mut diffs: std::collections::BTreeMap<String, usize> = Default::default();
        let (mut absolute, mut again, mut lengths, mut factories) = (0, 0, 0, 0);
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("upk"))).collect();
        files.sort();
        for path in files.iter().step_by((files.len() / limit).max(1)) {
            let Ok(pkg) = tempest_upk::PackageFile::open(path).and_then(|f| f.load()) else { continue };
            let names: Vec<String> = pkg.names.iter().map(|n| n.name.clone()).collect();
            for (i, _) in cache_exports(&pkg) {
                let data = &pkg.export_data[i];
                let (cache, layout) = read_export(&pkg, i).unwrap();
                absolute += layout.shaders.iter().chain(&layout.maps).filter(|s| !s.relative).count();
                for (s, sp) in cache.shaders.iter().zip(&layout.shaders) {
                    let bytes = data[sp.start..sp.end].to_vec();
                    let p0 = sp.parameters - sp.start;
                    let mut at: Vec<usize> = sp.names.iter().map(|n| n - sp.start).collect();
                    at.extend(vertex_factory_refs(&bytes[p0..], &pkg).into_iter().map(|n| p0 + n));
                    let Some((b0, at0, names0)) = seen.get(&s.id) else {
                        seen.insert(s.id, (bytes, at, names.clone()));
                        continue;
                    };
                    again += 1;
                    // A shader shared by maps of several vertex factories is stored with the parameters of one of them.
                    if b0.len() != bytes.len() {
                        lengths += 1;
                        continue;
                    }
                    let name = |b: &[u8], t: &[String], k: usize| t.get(u32::from_le_bytes(b[k..k + 4].try_into().unwrap()) as usize).map(|n| n.to_ascii_lowercase());
                    if *at0 != at {
                        *diffs.entry(format!("{}: names at {at0:?} / {at:?}", s.type_name.to_ascii_lowercase())).or_default() += 1;
                    } else if at.iter().any(|&k| name(b0, names0, k) != name(&bytes, &names, k)) {
                        // The parameters of another vertex factory with the same code and layout.
                        factories += 1;
                    }
                    if let Some(first) = (0..bytes.len()).find(|&k| b0[k] != bytes[k] && !at.iter().any(|&n| k >= n && k < n + 4)) {
                        *diffs.entry(format!("{}: parameters + {}", s.type_name.to_ascii_lowercase(), first as i64 - p0 as i64)).or_default() += 1;
                    }
                }
            }
        }
        println!("{} shaders, {again} seen again ({lengths} with another length, {factories} naming another vertex factory), {absolute} absolute offsets", seen.len());
        for (k, n) in &diffs {
            println!("  {n:6} {k}");
        }
        assert!(absolute == 0 && diffs.is_empty());
    }
}

#[cfg(test)]
mod probe {
    use super::*;

    /// `TEMPEST_A=<pkg> TEMPEST_B=<pkg>` (an edited package and what a delta of it gave): their
    /// caches hold the same bytes once every name, vertex factories included, is read as text.
    #[test]
    #[ignore]
    fn caches_read_the_same_by_name() {
        let open = |v: &str| tempest_upk::PackageFile::open(std::env::var(v).unwrap()).and_then(|f| f.load()).unwrap();
        let (a, b) = (open("TEMPEST_A"), open("TEMPEST_B"));
        let text = |pkg: &Package, i: usize| {
            let mut c = CacheData::read(&pkg.export_data[i][PAYLOAD..], pkg).unwrap();
            let mut names = Vec::new();
            c.each_name(&mut |n| {
                names.push((pkg.name_str(n.index).to_ascii_lowercase(), n.number));
                *n = FName::new(0);
            });
            (c.data, names, c.shaders, c.maps)
        };
        let same_tables = a.names.iter().map(|n| &n.name).eq(b.names.iter().map(|n| &n.name));
        let (ca, cb) = (cache_exports(&a), cache_exports(&b));
        assert_eq!(ca.iter().map(|c| c.1).collect::<Vec<_>>(), cb.iter().map(|c| c.1).collect::<Vec<_>>());
        for (&(i, platform), &(j, _)) in ca.iter().zip(&cb) {
            let (ta, tb) = (text(&a, i), text(&b, j));
            let moved = a.export_data[i] != b.export_data[j];
            eprintln!("platform {platform}: {} shaders, {} maps, {} names; name tables {}, bytes {}", ta.2, ta.3, ta.1.len(), if same_tables { "equal" } else { "differ" }, if moved { "differ" } else { "equal" });
            assert!(ta == tb, "platform {platform}: the caches differ");
            // …and as the reader sees them: every shader, and every map's shaders and expressions.
            let ((ra, _), (rb, _)) = (read_export(&a, i).unwrap(), read_export(&b, j).unwrap());
            assert!(ra.shaders.iter().map(|s| (&s.type_name, s.id)).eq(rb.shaders.iter().map(|s| (&s.type_name, s.id))), "platform {platform}: the shaders differ");
            let maps = |c: &ShaderCache, pkg: &Package| c.material_maps.iter().map(|m| (map_key(&m.key, pkg), m.shaders.clone(), m.mesh_maps.clone(), m.friendly_name.clone(), m.uniforms.clone())).collect::<Vec<_>>();
            assert!(maps(&ra, &a) == maps(&rb, &b), "platform {platform}: the material shader maps differ");
        }
    }

    /// `TEMPEST_SRC=<pkg> TEMPEST_DST=<pkg with objects copied from it>`: every map both hold reads the same, shaders included.
    #[test]
    #[ignore]
    fn copied_maps_read_the_same() {
        let open = |v: &str| tempest_upk::PackageFile::open(std::env::var(v).unwrap()).and_then(|f| f.load()).unwrap();
        let (src, dst) = (open("TEMPEST_SRC"), open("TEMPEST_DST"));
        let refs = |pkg: &Package, s: &CachedShader| vertex_factory_refs(&s.parameters, pkg);
        for (di, platform) in cache_exports(&dst) {
            let (si, _) = cache_exports(&src).into_iter().find(|c| c.1 == platform).unwrap();
            let ((sc, _), (dc, _)) = (read_export(&src, si).unwrap(), read_export(&dst, di).unwrap());
            let (mut maps, mut shaders) = (0, 0);
            for dm in &dc.material_maps {
                let key = map_key(&dm.key, &dst);
                let Some(sm) = sc.material_maps.iter().find(|m| map_key(&m.key, &src) == key) else { continue };
                maps += 1;
                let mut a = sm.clone();
                a.key = dm.key.clone();
                a.static_parameters = dm.static_parameters.clone();
                assert_eq!(map_key(&sm.static_parameters, &src), map_key(&dm.static_parameters, &dst));
                assert_eq!(a, *dm, "{}", dm.friendly_name);
                for (_, id) in dm.shaders.iter().chain(dm.mesh_maps.iter().flat_map(|m| m.shaders.iter())) {
                    let (Some(a), Some(b)) = (sc.shaders.iter().find(|s| s.id == *id), dc.shaders.iter().find(|s| s.id == *id)) else { continue };
                    shaders += 1;
                    assert_eq!((&a.type_name, a.frequency, a.platform, a.parameter_map_crc, a.num_instructions, a.parameters.len()), (&b.type_name, b.frequency, b.platform, b.parameter_map_crc, b.num_instructions, b.parameters.len()));
                    let (ra, rb) = (refs(&src, a), refs(&dst, b));
                    assert_eq!(ra, rb, "{}", a.type_name);
                    let (mut pa, mut pb) = (a.parameters.clone(), b.parameters.clone());
                    for &at in &ra {
                        let name = |p: &Package, d: &[u8]| p.name_str(u32::from_le_bytes(d[at..at + 4].try_into().unwrap())).to_ascii_lowercase();
                        assert_eq!(name(&src, &pa), name(&dst, &pb), "{}", a.type_name);
                        pa[at..at + 4].fill(0);
                        pb[at..at + 4].fill(0);
                    }
                    assert_eq!(pa, pb, "{}", a.type_name);
                }
            }
            println!("platform {platform}: {maps} maps in both, {shaders} shader references compared");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct In;
    impl UniformInputs for In {
        fn scalar(&self, name: &str) -> Option<f32> {
            (name == "Glow").then_some(3.0)
        }
        fn vector(&self, _: &str) -> Option<[f32; 4]> {
            None
        }
        fn time(&self) -> (f32, f32) {
            (2.0, 5.0)
        }
    }

    #[test]
    fn uniform_expressions_evaluate_like_the_engine() {
        let c = |v: [f32; 4]| Box::new(UniformExpr::Constant { value: v, value_type: 4 });
        let glow = Box::new(UniformExpr::ScalarParameter { name: "Glow".into(), default: 1.0 });
        // A parameter set by the instance, one left at its default.
        assert_eq!(glow.eval(&In)[0], 3.0);
        assert_eq!(UniformExpr::ScalarParameter { name: "Other".into(), default: 1.5 }.eval(&In)[0], 1.5);
        // Glow * (0.5, 1, 2, 1) is per component over the scalar's red channel layout.
        let mul = UniformExpr::FoldedMath { a: c([3.0; 4]), b: c([0.5, 1.0, 2.0, 1.0]), op: 2 };
        assert_eq!(mul.eval(&In), [1.5, 3.0, 6.0, 3.0]);
        // Append: two components of a, then b's.
        let app = UniformExpr::AppendVector { a: c([1.0, 2.0, 9.0, 9.0]), b: c([7.0, 8.0, 0.0, 0.0]), components_a: 2 };
        assert_eq!(app.eval(&In), [1.0, 2.0, 7.0, 8.0]);
        assert_eq!(UniformExpr::Sine { x: Box::new(UniformExpr::Time), cosine: false }.eval(&In)[0], 2.0f32.sin());
        assert_eq!(UniformExpr::Periodic(c([2.25, -0.25, 0.0, 0.0])).eval(&In)[..2], [0.25, 0.75]);
        let clamp = UniformExpr::Clamp { input: c([5.0, -1.0, 0.5, 0.0]), min: c([0.0; 4]), max: c([1.0; 4]) };
        assert_eq!(clamp.eval(&In), [1.0, 0.0, 0.5, 0.0]);
    }

    #[test]
    fn uniform_expressions_survive_json() {
        let c = |v: [f32; 4]| Box::new(UniformExpr::Constant { value: v, value_type: 4 });
        let e = UniformExpr::Clamp {
            input: Box::new(UniformExpr::FoldedMath { a: Box::new(UniformExpr::Sine { x: Box::new(UniformExpr::Time), cosine: true }), b: Box::new(UniformExpr::ScalarParameter { name: "Glow".into(), default: 1.0 }), op: 2 }),
            min: c([0.0; 4]),
            max: Box::new(UniformExpr::AppendVector { a: c([1.0; 4]), b: Box::new(UniformExpr::VectorParameter { name: "Tint".into(), default: [0.5; 4] }), components_a: 1 }),
        };
        assert_eq!(UniformExpr::from_json(&e.to_json()), Some(e.clone()));
        assert!(e.uses_time());
        assert!(!UniformExpr::ScalarParameter { name: "Glow".into(), default: 1.0 }.uses_time());
    }

    #[test]
    fn skip_offsets_are_relative_when_not_positive() {
        // -8 stored at 4..8: the target is 8 bytes after the field.
        let data = [0u8, 0, 0, 0, 0xf8, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut r = Reader::new(&data);
        r.seek(4);
        assert_eq!(skip_target(&mut r).unwrap(), 16);
    }
}
