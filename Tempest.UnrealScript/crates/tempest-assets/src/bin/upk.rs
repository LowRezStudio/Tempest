use std::path::{Path, PathBuf};

#[path = "upk/havok.rs"]
mod upk_havok;
use std::process::ExitCode;

use tempest_assets::dump::Dumper;
use tempest_assets::object::{package_layout, parse_export};
use tempest_assets::reflect::ClassDb;
use tempest_assets::verify::{merge_classes, verify_dir, verify_package};
use tempest_unrealscript::par;
use tempest_upk::{Package, PackageFile, PackageIndex, WriteOptions};

// Faster than the system heap for serve's many small parse allocations, and
// gives freed memory back (`workspace.trim`).
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

type Res = Result<(), Box<dyn std::error::Error>>;

fn usage() -> ExitCode {
    eprintln!(
        "upk — package / asset tool for Paladins\n\n\
         usage:\n  \
           upk info <pkg>                              summary, chunks, texture allocations\n  \
           upk ls <pkg> [filter]                       export table (substring filter on class or path)\n  \
           upk dump <pkg> [<idx|path>] [-I dir]        typed properties of one export (or all)\n  \
           upk extract <pkg> <idx|path> <out>          write one export's raw payload\n  \
           upk decompress <pkg> <out>                  rewrite uncompressed\n  \
           upk compress <pkg> <out> [--obscure]        rewrite LZO-compressed like the cooker\n  \
           upk is-compressed <pkg>                     prints true when stored LZO-compressed (the launcher's check)\n  \
           upk verify <dir|pkg>... [-I dir] [-j N] [--compressed] [--classes] [-v]\n                                              \
                                               round-trip every export and report coverage\n  \
           upk texture info <pkg> <idx|path> [-I dir]     format, size, where every mip lives\n  \
           upk texture export <pkg> <idx|path> <out.dds|out.png> [--mip N] [-I dir]\n  \
           upk texture export-all <pkg> <outdir> [--png] [-I dir]   every Texture2D of the package\n  \
           upk texture import <pkg> <idx|path> <in.png|in.dds> -o <out.upk> [--mips|--no-mips] [--format PF_DXT5] [-I dir]\n  \
           upk swf export <pkg> <idx|path> <out.gfx>          the compiled Scaleform movie (RawData)\n  \
           upk swf import <pkg> <idx|path> <in.gfx|swf> -o <out.upk>\n  \
           upk swf info <pkg> <idx|path>                     tags, texts, scripts and images of a movie\n  \
           upk swf verify <pkg>                              parse + rewrite every movie, byte-identical check\n  \
           upk swf dump <pkg> <dir>                          every movie of a package as <dir>/<path>.gfx\n  \
           upk as2 list <movie.gfx>                          the scripts of a movie (frame, init, clip, button actions)\n  \
           upk as2 pcode|source <movie.gfx> [<script>]       P-code / decompiled ActionScript of one script or all\n  \
           upk as2 verify <movie.gfx|dir>...                 P-code and decompile/compile round trips of every script\n  \
           upk as2 recompile <in.gfx> <out.gfx>              every script replaced by its decompiled source, compiled\n  \
           upk sound export <pkg> <idx|path> <out.ogg>        PC audio of a SoundNodeWave\n  \
           upk sound import <pkg> <idx|path> <in.ogg> -o <out.upk>\n  \
           upk anim info <pkg> <idx|path>                   frames, length, formats, keys per track of an AnimSequence\n  \
           upk anim verify <dir|pkg>...                     decode every AnimSequence, re-encode, byte-identical check\n  \
           upk mesh info <pkg> <idx|path>                    LODs, sections, bones of a static/skeletal mesh\n  \
           upk mesh export <pkg> <idx|path> <out.glb|out.fbx|out.obj> [--lod N] [--no-textures] [--no-skin]\n  \
           upk mesh import <pkg> <idx|path> <in.glb|in.gltf|in.fbx|in.obj> -o <out.upk> [--lod N]   replace the geometry\n  \
           upk inject <pkg> <idx|path> <in.bin> -o <out.upk>   replace an export's raw payload (inverse of extract)\n  \
           upk prop get <pkg> <idx|path> [Prop.Path[2].Member]\n  \
           upk prop set <pkg> <idx|path> <Prop.Path> <value> [<Prop.Path> <value>]... -o <out.upk>\n  \
           upk obj rename <pkg> <idx|path> <NewName> -o <out.upk>\n  \
           upk obj delete <pkg> <idx|path>... -o <out.upk>        (sub-objects too; references cleared)\n  \
           upk obj copy <src.upk> <idx|path> <dst.upk> -o <out.upk> [--outer <path>|--top] [--shallow]\n  \
           upk shaders stage <pkg> <material> tint|solid <r> <g> <b> -o <out.upk>   the material with its own base pass pixel shaders, their colour multiplied or replaced\n  \
           upk shaders adopt <pkg> <src.upk> -o <out.upk>      bring from <src> the compiled shaders of <pkg>'s materials that have none\n  \
           upk obj replace-with <pkg> <idx|path> <src.upk> <idx|path> -o <out.upk> [--shallow]   an export becomes a copy of another package's object (refs remapped; --shallow references what it uses)\n  \
           upk deps <pkg> <idx|path>                           what it references, what references it\n  \
           upk mod-dir <dir> --id <id> --name <name> [--version 1.0.0] [--author <name>] <file.upk>...\n                                              \
                                               mod folder for `tempest mod pack` (files/, manifest.toml)\n  \
           upk mod upgrade <mod.tempest|folder|file.upk> --game <dir> -o <out-dir> [--fast]\n                                              \
                                               the mod with every game file it changes as a delta of today's format (report as JSON on stdout)\n  \
           upk replace <pkg> <query> <replacement> -o <out.upk> [--names] [--dry-run]\n                                              \
                                               find & replace in property values (strings, names, object refs) and object names\n  \
           upk batch-import <cooked-dir> <files-dir> [-o <outdir>] [--dry-run] [-r]\n                                              \
                                               import <package>.<object>.<ext> files into their packages\n  \
           upk server strip <cooked-dir> -o <out-dir> [--keep-from <server-dir>] [--keep <name>]... [--drop <pattern>]... [--keep-client-only]\n                                              \
                                               [-j N] [--dry-run] [--in-place] [--report <out.json>]\n                                              \
                                               drop what a dedicated server never reads: texture mips, audio, light maps,\n                                              \
                                               the meshes' GPU data and the shader caches and, when told, the packages it\n                                              \
                                               never loads\n  \
           upk havok verify <dir|pkg>... [-v]               nav mesh tagfiles: rewrite byte-identical, values, mesh validity
  \
           upk havok dump|types <pkg> [<idx>] [--full]       nav mesh, cluster graph, AABB tree, annotations / tagfile types and items
  \
           upk havok extract <pkg> <idx> <out.hkt>           the tagfile of a HavokNavMeshActor
  \
           upk wwise ls <pck>                          banks, embedded and streamed media, events of a Wwise package\n  \
           upk wwise export <pck> <id|name> <out.ogg|out.wav|out.wem>   one media file (by id, or every media of a named event)\n  \
           upk wwise import <pck> <id> <in.ogg|in.wav|in.wem> -o <out.pck> [--quality 0.4]   replace a media file\n  \
           upk wwise event <pck> <id|name>             what an event plays, and when (variant, ally/enemy crossfade, switch state)\n  \
           upk wwise names <dir>                       game parameters, switches and states the banks under <dir> decide with\n  \
           upk wwise convert <in.wem|in.ogg|in.wav> <out.ogg|out.wem|out.wav> [--quality 0.4]   Wwise Vorbis <-> Ogg/WAV\n  \
           upk mcts ls <file.dat>                         tables and header of an assembly / Lang_*.dat marshal\n  \
           upk mcts dump <file.dat> <table> [--limit N] [--find <field>=<value>]   rows of a table as JSON lines\n  \
           upk mcts export <file.dat> <out.json>          the whole marshal as JSON\n  \
           upk mcts import <in.json> <out.dat>            JSON back to an obscured marshal\n  \
           upk mcts set <file.dat> <table> <key>=<id> <field>=<value>... -o <out.dat>   edit cells of one row\n  \
           upk mcts verify <file.dat|dir>...              parse + rewrite every .dat, byte-identical check\n  \
           upk delta create <base.upk|digest.json> <edited.upk> -o <out.tdelta> [--target <game path>]\n  \
                                                      what the edited package changed, as a mod delta\n  \
                     [--shared <dir>] [--share] [--share-min <bytes>]   payloads of 16 KiB+ as shared object files\n  \
                     [--fast]                         zstd instead of LZMA: much faster to make, about 30 % bigger\n  \
                                                      (<dir>/<sha256>.tobj, once for every delta using them; --share embeds)\n  \
           upk delta apply <pkg> <d.tdelta>... -o <out.upk> [--strict]   apply deltas over a package (in order)\n  \
           upk delta check <pkg> <installed.tdelta>... <new.tdelta>   what the new delta changes over the others: merged movies, conflicts (JSON)\n  \
           upk delta info <d.tdelta>                      target, operations, references\n  \
           upk delta digest <pkg> -o <digest.json>        canonical hashes of every object (a base for `create`)\n  \
           upk delta verify <base.upk> <edited.upk> [--share]   create + apply, compare with the edited package\n  \
           upk delta split <base.upk> <edited.upk> [-o <dir>]   one delta per changed object (a mod project's files); joins, applies and compares them\n  \
           upk delta batch <plan.json>                    several applies in one process, progress as JSON lines (the launcher's)\n  \
           upk delta create|apply|digest|verify with .dat or Wwise .pck files: rows of a marshal, or a package's\n  \
                                                      entries, bank objects and media (`kind: \"pck\"`)\n  \
           upk v3 resolve <plan.json>                     generate .tempest/v3/manifest.json and resolve deltas/ini/loc/json (JSON lines)\n  \
           upk v3 inspect <manifest.json>                 print a summary of a v3 manifest\n  \
           upk mcts tokens [<game dir>]                   where the field/function tables come from\n  \
           (mcts: --tokens <MctsInterface.dll> uses that binary's tables; default: the game's next to the file, else built-in)\n  \
           upk live baseline <cooked-dir> <state-dir> [<result.json>]   record what every movie package holds (hot reload)\n  \
           upk live changes <request.json> [<result.json>]   what changed packages changed against their record\n  \
           upk light info <pkg> <idx|path> [-I dir]      a static mesh component's light map (lights, textures, scales)\n  \
           upk light export <pkg> <idx|path> <out.png> [--exposure E]   its decoded irradiance\n  \
           upk light stats <pkg>... [-I dir]              encoding checks over every light map of the packages\n  \
           upk light bake <map_P.upk> -o <outdir> [--level <name>]... [--component <level>:<idx>]... [--shadow-samples N]\n  \
                          [--sky-samples N] [--indirect N] [--path-traced [--bounces N]] [--compare] [--no-write]   bake static light maps (lightbake/)\n  \
           upk serve                                  JSON-lines RPC over stdin/stdout (the Studio backend)\n\n\
         -I dir: directory holding the script packages (default: the package's own directory)\n\
         -j N: worker threads (default: all cores, or USCRIPT_JOBS)"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return usage();
    }
    let r = match args[0].as_str() {
        "info" if args.len() >= 2 => cmd_info(&args[1]),
        "ls" if args.len() >= 2 => cmd_ls(&args[1], args.get(2).map(|s| s.as_str())),
        "dump" if args.len() >= 2 => cmd_dump(&args[1..]),
        "extract" if args.len() >= 4 => cmd_extract(&args[1], &args[2], &args[3]),
        "inject" if args.len() >= 4 => cmd_inject(&args[1..]),
        "decompress" if args.len() >= 3 => cmd_rewrite(&args[1], &args[2], false, false),
        "compress" if args.len() >= 3 => cmd_rewrite(&args[1], &args[2], true, args.iter().any(|a| a == "--obscure")),
        "is-compressed" if args.len() >= 2 => cmd_is_compressed(&args[1]),
        "verify" if args.len() >= 2 => cmd_verify(&args[1..]),
        "texture" if args.len() >= 3 => cmd_texture(&args[1..]),
        "mesh" if args.len() >= 3 => cmd_mesh(&args[1..]),
        "anim" if args.len() >= 3 => cmd_anim(&args[1..]),
        "prop" if args.len() >= 4 => cmd_prop(&args[1..]),
        "obj" if args.len() >= 4 => cmd_obj(&args[1..]),
        "deps" if args.len() >= 3 => cmd_deps(&args[1], &args[2], &args[1..]),
        "shaders" if args.len() >= 2 => cmd_shaders(&args[1..]),
        "mod-dir" if args.len() >= 2 => cmd_mod_dir(&args[1..]),
        "mod" if args.len() >= 3 && args[1] == "upgrade" => cmd_mod_upgrade(&args[2..]),
        "delta" if args.len() >= 3 => cmd_delta(&args[1..]),
        "v3" if args.len() >= 3 => cmd_v3(&args[1..]),
        "swf" if args.len() >= 3 && (args[1] == "verify" || args[1] == "info" || args[1] == "dump") => cmd_swf(&args[1..]),
        "swf" if args.len() >= 4 => cmd_media(&args[1..], true),
        "as2" if args.len() >= 3 => cmd_as2(&args[1..]),
        "sound" if args.len() >= 4 => cmd_media(&args[1..], false),
        "imagediff" if args.len() >= 2 => cmd_imagediff(&args[1]),
        "native-debug" if args.len() >= 3 => cmd_native_debug(&args[1], &args[2], &args[1..]),
        "replace" if args.len() >= 4 => cmd_replace(&args[1..]),
        "batch-import" if args.len() >= 3 => cmd_batch_import(&args[1..]),
        "server" if args.len() >= 3 => cmd_server(&args[1..]),
        "wwise" if args.len() >= 3 => cmd_wwise(&args[1..]),
        "mcts" if args.len() >= 2 => cmd_mcts(&args[1..]),
        "live" if args.len() >= 3 => cmd_live(&args[1..]),
        "light" if args.len() >= 3 => cmd_light(&args[1..]),
        "havok" if args.len() >= 3 => upk_havok::cmd(&args[1..]),
        "serve" => {
            tempest_assets::serve::main();
            return ExitCode::SUCCESS;
        }
        _ => return usage(),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `-I dir` or the package's directory.
fn script_dir(args: &[String], pkg_path: &str) -> PathBuf {
    if let Some(i) = args.iter().position(|a| a == "-I") {
        if let Some(d) = args.get(i + 1) {
            return PathBuf::from(d);
        }
    }
    Path::new(pkg_path).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

fn load_db(dir: &Path) -> Result<ClassDb, Box<dyn std::error::Error>> {
    let t = std::time::Instant::now();
    let db = ClassDb::load_dir(dir)?;
    eprintln!("class db: {} packages from {} ({:.1}s)", db.package_names().len(), dir.display(), t.elapsed().as_secs_f32());
    Ok(db)
}

fn cmd_info(path: &str) -> Res {
    let pf = PackageFile::open(path)?;
    let pkg = pf.tables();
    print!("{}", pkg.summary);
    println!("was compressed:     {}", pkg.was_compressed);
    println!("package name:       {}", pkg.package_name());
    println!("image size:         {} bytes", pf.image_len());
    println!("header tail:        {} bytes", pkg.header_tail.len());
    for (i, c) in pkg.summary.compressed_chunks.iter().enumerate() {
        println!("chunk {i}:            unc @{} size {} / comp @{} size {}", c.uncompressed_offset, c.uncompressed_size, c.compressed_offset, c.compressed_size);
    }
    println!("additional pkgs:    {:?}", pkg.summary.additional_packages_to_cook);
    for (i, t) in pkg.summary.texture_allocations.iter().enumerate() {
        println!("texture alloc {i}:    {}x{} mips={} format={} flags={:#x} exports={:?}", t.size_x, t.size_y, t.num_mips, t.format, t.tex_create_flags, t.export_indices);
    }
    Ok(())
}

fn cmd_is_compressed(path: &str) -> Res {
    let pf = PackageFile::open(path)?;
    println!("{}", pf.tables().was_compressed);
    Ok(())
}

fn cmd_ls(path: &str, filter: Option<&str>) -> Res {
    let pf = PackageFile::open(path)?;
    let pkg = pf.tables();
    let d = Dumper::new(pkg);
    for i in 0..pkg.exports.len() {
        let line = d.export_line(i);
        if let Some(f) = filter {
            if !line.to_ascii_lowercase().contains(&f.to_ascii_lowercase()) {
                continue;
            }
        }
        println!("{line}");
    }
    Ok(())
}

/// Resolve `<idx|path>` to an export index.
/// `upk shaders <pkg> [material]`: the package's shader caches; with a name, that material's shader maps,
/// uniform expressions and whether each shader's code is in the folder's code storage.
fn cmd_shaders(args: &[String]) -> Res {
    use tempest_assets::shadercache::{open_storages, package_caches};
    // `upk shaders stage <pkg> <material> tint|solid <r> <g> <b> -o <out.upk>`: the material drawn with its own copies of its base pass
    // pixel shaders, their colour multiplied or replaced.
    if args[0] == "stage" {
        use tempest_assets::edit::Editor;
        use tempest_assets::shader_patch::Stage;
        let path = args.get(1).ok_or("missing package")?;
        let out = args.iter().position(|a| a == "-o").and_then(|p| args.get(p + 1)).ok_or("missing -o <out.upk>")?;
        let c = |k: usize| args.get(k).and_then(|v| v.parse::<f32>().ok()).ok_or("missing colour: <r> <g> <b>");
        let rgb = [c(4)?, c(5)?, c(6)?];
        let stage = match args.get(3).map(String::as_str) {
            Some("tint") => Stage::Tint(rgb),
            Some("solid") => Stage::Solid(rgb),
            _ => return Err("the stage is tint or solid".into()),
        };
        let dir = script_dir(args, path);
        let db = load_db(&dir)?;
        let (sm3, sm5) = (open_storages(&dir, "PC-D3D-SM3"), open_storages(&dir, "PC-D3D-SM5"));
        let mut ed = Editor::open(&db, path)?;
        let i = ed.find(args.get(2).ok_or("missing material")?)?;
        let code_of = |platform: u8, id: &tempest_upk::io::Guid| (if platform == 0 { &sm3 } else { &sm5 }).iter().find_map(|st| st.code(id).ok().flatten()).filter(|c| c.len() > 4).map(|c| c[4..].to_vec());
        let (n, warnings) = ed.stage_material(i, stage, &code_of)?;
        for w in warnings {
            eprintln!("warning: {w}");
        }
        eprintln!("{} material shader maps and {} shaders added (all platforms)", n.maps, n.shaders);
        ed.save(out)?;
        return Ok(());
    }
    // `upk shaders adopt <pkg> <src.upk> -o <out.upk>`: the compiled shaders of <pkg>'s materials that <src> has and <pkg> lacks.
    if args[0] == "adopt" {
        use tempest_assets::edit::Editor;
        let path = args.get(1).ok_or("missing package")?;
        let src_path = args.get(2).ok_or("missing source package")?;
        let out = args.iter().position(|a| a == "-o").and_then(|p| args.get(p + 1)).ok_or("missing -o <out.upk>")?;
        let db = load_db(&script_dir(args, path))?;
        let mut ed = Editor::open(&db, path)?;
        let src = Editor::open(&db, src_path)?;
        let (n, warnings) = ed.adopt_shader_maps(&src);
        for w in warnings {
            eprintln!("warning: {w}");
        }
        eprintln!("{} material shader maps and {} shaders added (all platforms)", n.maps, n.shaders);
        ed.save(out)?;
        return Ok(());
    }
    let path = Path::new(&args[0]);
    let pkg = PackageFile::open(path)?.load()?;
    let filter = args.get(1).filter(|f| !f.starts_with("--")).map(|f| f.to_ascii_lowercase());
    let storages = open_storages(path.parent().unwrap_or(Path::new(".")), "PC-D3D-SM3");
    // Records carrying their own code (shaders made here) need no storage.
    let inline: std::collections::HashMap<tempest_upk::io::Guid, Vec<u8>> = package_caches(&pkg).into_iter().filter_map(|c| c.ok()).flat_map(|c| c.shaders).filter(|s| !s.code.is_empty()).map(|s| (s.id, s.code)).collect();
    let code_of = |id: &tempest_upk::io::Guid| inline.get(id).cloned().or_else(|| storages.iter().find_map(|st| st.code(id).ok().flatten()).filter(|c| c.len() > 4).map(|c| c[4..].to_vec()));
    // `--check`: parse and translate every shader of the package's SM3 cache; what cannot be, by reason.
    if args.iter().any(|a| a == "--check") {
        let mut reasons: std::collections::BTreeMap<String, usize> = Default::default();
        let (mut ok, mut constants) = (0, std::collections::BTreeMap::<String, usize>::new());
        for cache in package_caches(&pkg) {
            let cache = cache?;
            for s in cache.shaders.iter().filter(|s| s.platform == 0) {
                let Some(code) = code_of(&s.id) else { continue };
                match tempest_assets::d3d9::Shader::parse(&code).and_then(|sh| sh.check().map(|_| sh)) {
                    Ok(sh) => {
                        ok += 1;
                        for c in &sh.constants {
                            *constants.entry(format!("{:?} {}", sh.stage, c.name)).or_default() += 1;
                        }
                    }
                    Err(e) => *reasons.entry(e).or_default() += 1,
                }
            }
        }
        println!("{ok} shaders translate");
        for (r, n) in reasons {
            println!("  {n} fail: {r}");
        }
        if args.iter().any(|a| a == "--constants") {
            for (c, n) in constants {
                println!("  {n:6} {c}");
            }
        }
        return Ok(());
    }
    // `--wgsl <vertex factory> <vertex shader type> <pixel shader type>`: the pair of the named material as WGSL.
    let wgsl = args.iter().position(|a| a == "--wgsl").map(|k| (args.get(k + 1).cloned().unwrap_or_default(), args.get(k + 2).cloned().unwrap_or_default(), args.get(k + 3).cloned().unwrap_or_default()));
    for cache in package_caches(&pkg) {
        let cache = cache?;
        let found = cache.shaders.iter().filter(|s| storages.iter().any(|st| st.contains(&s.id))).count();
        println!("shader cache: platform {}, priority {}, {} shaders ({found} with code in the storage), {} material shader maps", cache.platform, cache.priority, cache.shaders.len(), cache.material_maps.len());
        for m in &cache.material_maps {
            let Some(f) = &filter else {
                println!("  {} [{}] {} mesh maps, {}+{} pixel uniforms, {} textures", m.friendly_name, m.material_id, m.mesh_maps.len(), m.uniforms.pixel.vectors.len(), m.uniforms.pixel.scalars.len(), m.uniforms.pixel.textures_2d.len());
                continue;
            };
            if !m.friendly_name.to_ascii_lowercase().contains(f) {
                continue;
            }
            if let Some((vf, vs, ps)) = &wgsl {
                if m.platform != 0 {
                    continue;
                }
                let (Some(vs_id), Some(ps_id)) = (m.mesh_shader(vf, vs), m.mesh_shader(vf, ps)) else { return Err("no such vertex factory or shader type in this material's map".into()) };
                let (vs_code, ps_code) = (code_of(&vs_id).ok_or("no vertex shader code")?, code_of(&ps_id).ok_or("no pixel shader code")?);
                let (vs, ps) = (tempest_assets::d3d9::Shader::parse(&vs_code)?, tempest_assets::d3d9::Shader::parse(&ps_code)?);
                for (stage, sh) in [("vertex", &vs), ("pixel", &ps)] {
                    for c in &sh.constants {
                        println!("// {stage} {:?} {} x{} {}: {}x{}", c.set, c.register, c.count, c.name, c.rows, c.columns);
                    }
                }
                let module = tempest_assets::d3d9::translate(&vs, &ps, &|_| false, &|_| false)?;
                println!("// vertex inputs: {}", module.vertex_inputs.iter().map(|s| s.name()).collect::<Vec<_>>().join(", "));
                println!("{}", module.wgsl);
                return Ok(());
            }
            println!("  {} [{}] key {} ({} switches) platform {}", m.friendly_name, m.material_id, m.key.base_material_id, m.key.static_switch_parameters.len(), m.platform);
            for (k, e) in m.uniforms.pixel.vectors.iter().enumerate() {
                println!("    pixel vector {k}: {e:?}");
            }
            for (k, e) in m.uniforms.pixel.scalars.iter().enumerate() {
                println!("    pixel scalar {k}: {e:?}");
            }
            for (k, e) in m.uniforms.pixel.textures_2d.iter().enumerate() {
                println!("    pixel texture {k}: {e:?}");
            }
            for (k, e) in m.uniforms.cube_textures.iter().enumerate() {
                println!("    cube texture {k}: {e:?}");
            }
            println!("    vertex: {} vectors, {} scalars, {} textures", m.uniforms.vertex.vectors.len(), m.uniforms.vertex.scalars.len(), m.uniforms.vertex.textures_2d.len());
            for (t, id) in &m.shaders {
                println!("    material shader {t} {id}");
            }
            for mm in &m.mesh_maps {
                println!("    {}:", mm.vertex_factory);
                for (t, id) in &mm.shaders {
                    let size = inline.get(id).map(|c| c.len() + 4).or_else(|| storages.iter().find_map(|st| st.code(id).ok().flatten()).map(|c| c.len()));
                    println!("      {t} {id} {}", size.map(|s| format!("{s} bytes")).unwrap_or_else(|| "no code".into()));
                }
            }
        }
        if let (Some(out), Some(id)) = (args.get(3), args.get(2)) {
            // `upk shaders <pkg> <material> <shader id> <out>`: one shader's bytecode.
            let shader = cache.shaders.iter().find(|s| s.id.to_string().eq_ignore_ascii_case(id)).ok_or("no such shader id in the cache")?;
            let code = storages.iter().find_map(|st| st.code(&shader.id).ok().flatten()).ok_or("the storage has no code for it")?;
            std::fs::write(out, &code)?;
            println!("wrote {} bytes of {} to {out}", code.len(), shader.type_name);
        }
    }
    Ok(())
}

fn find_export(pkg: &Package, what: &str) -> Result<usize, Box<dyn std::error::Error>> {
    if let Ok(i) = what.parse::<usize>() {
        if i < pkg.exports.len() {
            return Ok(i);
        }
        return Err(format!("export {i} out of range (have {})", pkg.exports.len()).into());
    }
    pkg.find_export(what, None).ok_or_else(|| format!("no export named {what}").into())
}

fn cmd_dump(args: &[String]) -> Res {
    let path = &args[0];
    let what = args.get(1).filter(|a| !a.starts_with('-')).map(|s| s.as_str());
    let db = load_db(&script_dir(args, path))?;
    let pf = PackageFile::open(path)?;
    let pkg = pf.load()?;
    let d = Dumper::new(&pkg);
    let layout = package_layout(&pkg);
    let range: Vec<usize> = match what {
        Some(w) => vec![find_export(&pkg, w)?],
        None => (0..pkg.exports.len()).collect(),
    };
    let mut out = String::new();
    for i in range {
        out.clear();
        out.push_str(&d.export_line(i));
        out.push('\n');
        let p = parse_export(&db, &pkg, layout, i, &pkg.export_data[i]);
        d.parsed(&p, &mut out);
        print!("{out}");
    }
    Ok(())
}

fn cmd_extract(path: &str, what: &str, out: &str) -> Res {
    let pf = PackageFile::open(path)?;
    let i = find_export(pf.tables(), what)?;
    let data = pf.export_data(i)?;
    std::fs::write(out, &data)?;
    eprintln!("wrote {} bytes of {} to {out}", data.len(), pf.tables().full_name(PackageIndex::export(i)));
    Ok(())
}

fn cmd_inject(args: &[String]) -> Res {
    use tempest_assets::edit::Editor;
    let path = &args[0];
    let db = load_db(&script_dir(args, path))?;
    let mut ed = Editor::open(&db, path)?;
    let i = ed.find(&args[1])?;
    let out = out_arg(args)?;
    let bytes = std::fs::read(&args[2])?;
    eprintln!("replacing {} ({} bytes) with {} bytes", ed.pkg.full_name(PackageIndex::export(i)), ed.pkg.export_data[i].len(), bytes.len());
    ed.set_raw(i, bytes)?;
    ed.save(&out)?;
    eprintln!("wrote {out}");
    Ok(())
}

fn cmd_rewrite(path: &str, out: &str, compress: bool, obscure: bool) -> Res {
    let pf = PackageFile::open(path)?;
    let mut pkg = pf.load()?;
    let obscure = obscure || (compress && pkg.summary.compression_flags & tempest_upk::flags::compression::OBSCURED != 0);
    pkg.save(out, &WriteOptions { compress, obscure })?;
    Ok(())
}

fn cmd_verify(args: &[String]) -> Res {
    let mut targets: Vec<PathBuf> = Vec::new();
    let mut script: Option<PathBuf> = None;
    let mut check_compressed = false;
    let mut classes = false;
    let mut verbose = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-I" => {
                script = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "-j" => {
                if let Some(n) = args.get(i + 1).and_then(|v| v.parse().ok()) {
                    par::set_jobs(n);
                }
                i += 1;
            }
            "--compressed" => check_compressed = true,
            "--classes" => classes = true,
            "-v" => verbose = true,
            a => targets.push(PathBuf::from(a)),
        }
        i += 1;
    }
    if targets.is_empty() {
        return Err("nothing to verify".into());
    }
    let script_dir = script.unwrap_or_else(|| {
        let t = &targets[0];
        if t.is_dir() { t.clone() } else { t.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from(".")) }
    });
    let db = load_db(&script_dir)?;
    let t0 = std::time::Instant::now();
    let mut reports = Vec::new();
    for t in &targets {
        if t.is_dir() {
            reports.extend(verify_dir(&db, t, check_compressed));
        } else {
            reports.push(verify_package(&db, t, check_compressed));
        }
    }
    let mut bad = 0;
    let mut recompressed = (0usize, 0usize);
    let (mut exports, mut full, mut raw, mut partial, mut tail, mut mism) = (0, 0, 0, 0, 0, 0);
    for r in &reports {
        exports += r.exports;
        full += r.full;
        raw += r.raw;
        partial += r.partial_values;
        tail += r.with_tail;
        mism += r.mismatches;
        // Re-compression is informational: the cooker uses LZO Professional
        // (`lzopro_lzo1x_1_14_compress`), whose output our LZO1X encoder
        // cannot reproduce bit-for-bit; the game accepts either stream.
        let ok = r.error.is_none() && r.mismatches == 0 && r.image_identical;
        if !ok {
            bad += 1;
        }
        if let Some(c) = r.compressed_identical {
            recompressed.0 += c as usize;
            recompressed.1 += 1;
        }
        if verbose || !ok {
            let mut flags = Vec::new();
            if let Some(e) = &r.error {
                flags.push(format!("ERROR {e}"));
            }
            if r.mismatches > 0 {
                flags.push(format!("{} export mismatches", r.mismatches));
            }
            if !r.image_identical && r.error.is_none() {
                flags.push("image differs".into());
            }
            if r.compressed_identical == Some(false) {
                flags.push("(recompressed bytes differ: LZO Pro)".into());
            }
            println!(
                "{:<48} exports={:<6} full={:<6} raw={:<4} partial={:<5} tail={:<6} {}",
                r.name,
                r.exports,
                r.full,
                r.raw,
                r.partial_values,
                r.with_tail,
                flags.join(", ")
            );
            for s in &r.mismatch_samples {
                println!("    mismatch: {s}");
            }
            for s in &r.raw_samples {
                println!("    unparsed: {s}");
            }
        }
    }
    println!();
    println!("packages: {} ({} with problems)   time: {:.1}s", reports.len(), bad, t0.elapsed().as_secs_f32());
    println!("exports:  {exports}");
    println!("  fully understood:        {full} ({:.2}%)", pct(full, exports));
    println!("  with native tail:        {tail} ({:.2}%)", pct(tail, exports));
    println!("  with raw property values:{partial} ({:.2}%)", pct(partial, exports));
    println!("  header unparsed:         {raw} ({:.2}%)", pct(raw, exports));
    println!("  round-trip mismatches:   {mism}");
    if recompressed.1 > 0 {
        println!("  recompressed identical:  {} of {} (informational; the cooker's LZO Pro stream differs)", recompressed.0, recompressed.1);
    }
    if classes {
        println!();
        println!("{:<48} {:>8} {:>8} {:>6} {:>8} {:>8} {:>12} {:>6}", "class", "exports", "full", "raw", "partial", "tail", "tail bytes", "mism");
        let merged = merge_classes(&reports);
        let mut rows: Vec<_> = merged.into_iter().collect();
        rows.sort_by(|a, b| (b.1.exports - b.1.full).cmp(&(a.1.exports - a.1.full)).then(a.0.cmp(&b.0)));
        for (name, s) in rows {
            println!("{:<48} {:>8} {:>8} {:>6} {:>8} {:>8} {:>12} {:>6}", name, s.exports, s.full, s.raw, s.partial_values, s.with_tail, s.tail_bytes, s.mismatches);
        }
    }
    if bad > 0 {
        return Err(format!("{bad} package(s) did not round-trip").into());
    }
    Ok(())
}

fn pct(n: usize, d: usize) -> f64 {
    if d == 0 { 0.0 } else { n as f64 * 100.0 / d as f64 }
}

/// Debug: where does a rebuilt image first differ from the original?
fn cmd_imagediff(path: &str) -> Res {
    let pf = PackageFile::open(path)?;
    let mut pkg = pf.load()?;
    let total = pf.image_len();
    let orig = pf.read_range(0, total)?.into_owned();
    let s0 = pkg.summary.clone();
    let out = pkg.to_bytes(&WriteOptions { compress: false, obscure: false });
    println!("original image {} bytes, rebuilt {} bytes", orig.len(), out.len());
    let first = orig.iter().zip(out.iter()).position(|(a, b)| a != b);
    let region = |off: usize| -> String {
        let s = &s0;
        if off < s.name_offset as usize { return "summary".into(); }
        if off < s.import_offset as usize { return "names".into(); }
        if off < s.export_offset as usize { return "imports".into(); }
        if off < s.depends_offset as usize { return "exports table".into(); }
        if off < s.total_header_size as usize { return "depends/guids/header tail".into(); }
        for (i, e) in pkg.exports.iter().enumerate() {
            let a = e.serial_offset as usize;
            if off >= a && off < a + e.serial_size as usize { return format!("export {i} ({}) +{}", pkg.full_name(PackageIndex::export(i)), off - a); }
        }
        "gap between payloads".into()
    };
    let after = s0.name_offset.max(0) as usize;
    let first_tables = orig[after..].iter().zip(out[after..].iter()).position(|(a, b)| a != b).map(|p| p + after);
    if let Some(off) = first_tables {
        println!("first difference after the summary at {off} [orig region: {}]: orig {:02x?} ours {:02x?}", region(off), &orig[off..(off + 16).min(orig.len())], &out[off..(off + 16).min(out.len())]);
    } else {
        println!("tables and payloads identical");
    }
    match first {
        Some(off) => println!("first difference at {off} ({}) [orig region: {}]", off, region(off)),
        None if orig.len() == out.len() => println!("identical"),
        None => println!("common prefix identical; length differs"),
    }
    // Layout facts.
    let mut offs: Vec<(i32, i32, usize)> = pkg.exports.iter().enumerate().map(|(i, e)| (e.serial_offset, e.serial_size, i)).collect();
    let monotonic = offs.windows(2).all(|w| w[0].0 <= w[1].0);
    println!("export payloads in table order: {monotonic}");
    offs.sort();
    let mut gaps = 0;
    let mut cur = s0.total_header_size as usize;
    for &(o, sz, _) in &offs {
        if o as usize > cur { gaps += 1; }
        cur = cur.max(o as usize + sz as usize);
    }
    println!("gaps between payloads: {gaps}; trailing: {} bytes; header tail: {} bytes", pkg.trailing.len(), pkg.header_tail.len());
    if !s0.compressed_chunks.is_empty() {
        let obscure = s0.compression_flags & tempest_upk::flags::compression::OBSCURED != 0;
        pkg.summary = s0.clone();
        let comp = pkg.to_bytes(&WriteOptions { compress: true, obscure });
        let origf = std::fs::read(path)?;
        println!("compressed: original {} bytes, rebuilt {} bytes, chunks {} vs {}", origf.len(), comp.len(), s0.compressed_chunks.len(), pkg.summary.compressed_chunks.len());
        for (i, (a, b)) in s0.compressed_chunks.iter().zip(pkg.summary.compressed_chunks.iter()).enumerate().take(6) {
            println!("  chunk {i}: orig unc {}+{} comp {}+{} | ours unc {}+{} comp {}+{}", a.uncompressed_offset, a.uncompressed_size, a.compressed_offset, a.compressed_size, b.uncompressed_offset, b.uncompressed_size, b.compressed_offset, b.compressed_size);
        }
        if let Some(off) = origf.iter().zip(comp.iter()).position(|(a, b)| a != b) {
            println!("  first compressed difference at {off}");
        }
    }
    Ok(())
}

fn cmd_texture(args: &[String]) -> Res {
    use tempest_assets::object::{Native, Parsed};
    use tempest_assets::texcache::{MipLocation, TextureSource};
    use tempest_assets::texture_ops;
    let sub = args[0].as_str();
    let path = args.get(1).ok_or("missing package")?;
    let dir = script_dir(args, path);
    let db = load_db(&dir)?;
    let src = TextureSource::open(&dir)?;
    if src.index.is_none() {
        eprintln!("note: no MergedFileIndexCache.bin in {}; only inline mips are reachable", dir.display());
    }
    let pf = PackageFile::open(path)?;
    let pkg = pf.load()?;
    let pkg_name = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let layout = package_layout(&pkg);
    let parse = |i: usize| -> Result<tempest_assets::object::Object, Box<dyn std::error::Error>> {
        match parse_export(&db, &pkg, layout, i, &pkg.export_data[i]) {
            Parsed::Object(o) if matches!(o.native, Native::Texture2D(_)) => Ok(o),
            _ => Err(format!("{} is not a decoded Texture2D", pkg.full_name(PackageIndex::export(i))).into()),
        }
    };
    let loc_text = |l: &MipLocation| match l {
        MipLocation::Inline => "inline".to_string(),
        MipLocation::Unused => "unused (stripped)".to_string(),
        MipLocation::Missing => "MISSING".to_string(),
        MipLocation::Cache { file, offset, size_on_disk, size } => format!("{file}.tfc @{offset} ({size_on_disk} stored, {size} bytes)"),
    };
    match sub {
        "info" => {
            let i = find_export(&pkg, args.get(2).ok_or("missing export")?)?;
            let o = parse(i)?;
            let info = texture_ops::texture_info(&db, &pkg, &pkg_name, &src, i, &o)?;
            println!("{}", pkg.full_name(PackageIndex::export(i)));
            println!("engine path: {}", info.path);
            println!("format:      {}{}", info.format_name, if info.format.is_none() { " (unsupported for export)" } else { "" });
            println!("size:        {}x{}{}", info.width, info.height, if info.lightmap { " (lightmap)" } else { "" });
            for m in &info.mips {
                println!("  mip {:2}  {:5}x{:<5} {}", m.index, m.width, m.height, loc_text(&m.location));
            }
        }
        "export" => {
            let i = find_export(&pkg, args.get(2).ok_or("missing export")?)?;
            let out = args.get(3).ok_or("missing output file")?;
            let mip = args.iter().position(|a| a == "--mip").and_then(|p| args.get(p + 1)).and_then(|v| v.parse().ok()).unwrap_or(0);
            let o = parse(i)?;
            let bytes = if out.to_ascii_lowercase().ends_with(".png") {
                texture_ops::export_png(&db, &pkg, &pkg_name, &src, i, &o, mip)?
            } else {
                texture_ops::export_dds(&db, &pkg, &pkg_name, &src, i, &o)?
            };
            std::fs::write(out, &bytes)?;
            eprintln!("wrote {} bytes to {out}", bytes.len());
        }
        "import" => {
            let i = find_export(&pkg, args.get(2).ok_or("missing export")?)?;
            let input = args.get(3).ok_or("missing input image")?;
            let out = args.iter().position(|a| a == "-o").and_then(|p| args.get(p + 1)).ok_or("missing -o <out.upk>")?;
            let mips = if args.iter().any(|a| a == "--no-mips") { Some(false) } else if args.iter().any(|a| a == "--mips") { Some(true) } else { None };
            let mut opts = texture_ops::ImportOptions { mips, format: None, keep_alpha: false, pad_blocks: false };
            if let Some(f) = args.iter().position(|a| a == "--format").and_then(|p| args.get(p + 1)) {
                opts.format = Some(tempest_assets::dds::PixelFormat::from_name(f).ok_or_else(|| format!("unknown pixel format {f}"))?);
            }
            let bytes = std::fs::read(input)?;
            let source = if input.to_ascii_lowercase().ends_with(".dds") {
                let d = tempest_assets::dds::read_dds(&bytes)?;
                texture_ops::ImportSource::Encoded { format: d.format, width: d.width, height: d.height, mips: d.mips }
            } else {
                let (w, h, rgba) = tempest_assets::dds::read_png(&bytes)?;
                texture_ops::ImportSource::Rgba { width: w, height: h, rgba }
            };
            let mut o = parse(i)?;
            let mut pkg = pkg;
            texture_ops::import(&db, &mut pkg, i, &mut o, source, &opts)?;
            save_with_export(&mut pkg, i, &o, out)?;
        }
        "export-all" => {
            let outdir = PathBuf::from(args.get(2).ok_or("missing output dir")?);
            let png = args.iter().any(|a| a == "--png");
            std::fs::create_dir_all(&outdir)?;
            let (mut ok, mut failed) = (0, 0);
            for i in 0..pkg.exports.len() {
                if !db.class_is_a(&pkg.class_name_of(PackageIndex::export(i)), "Texture2D") {
                    continue;
                }
                let Ok(o) = parse(i) else { continue };
                let name = pkg.object_path(PackageIndex::export(i)).replace(['/', '\\', ':'], "_");
                let r = if png {
                    texture_ops::export_png(&db, &pkg, &pkg_name, &src, i, &o, 0).map(|b| (b, format!("{name}.png")))
                } else {
                    texture_ops::export_dds(&db, &pkg, &pkg_name, &src, i, &o).map(|b| (b, format!("{name}.dds")))
                };
                match r {
                    Ok((bytes, file)) => {
                        std::fs::write(outdir.join(file), bytes)?;
                        ok += 1;
                    }
                    Err(e) => {
                        failed += 1;
                        if failed <= 10 {
                            eprintln!("{}: {e}", pkg.object_path(PackageIndex::export(i)));
                        }
                    }
                }
            }
            println!("exported {ok}, failed {failed}");
        }
        _ => return Err(format!("unknown texture subcommand {sub}").into()),
    }
    Ok(())
}

/// Store a rewritten export and save the package like the original was
/// stored (compressed and obscured, or plain).
fn save_with_export(pkg: &mut Package, i: usize, obj: &tempest_assets::object::Object, out: &str) -> Res {
    let none = tempest_assets::object::none_name(pkg);
    let data = tempest_assets::object::write_object(obj, none);
    pkg.set_export_data(i, data);
    let obscure = pkg.summary.compression_flags & tempest_upk::flags::compression::OBSCURED != 0;
    let compress = pkg.was_compressed;
    pkg.save(out, &WriteOptions { compress, obscure })?;
    eprintln!("wrote {out}");
    Ok(())
}

fn cmd_media(args: &[String], swf: bool) -> Res {
    use tempest_assets::media;
    use tempest_assets::object::Parsed;
    let sub = args[0].as_str();
    let path = &args[1];
    let dir = script_dir(args, path);
    let db = load_db(&dir)?;
    let pf = PackageFile::open(path)?;
    let mut pkg = pf.load()?;
    let layout = package_layout(&pkg);
    let i = find_export(&pkg, args.get(2).ok_or("missing export")?)?;
    let Parsed::Object(mut o) = parse_export(&db, &pkg, layout, i, &pkg.export_data[i]) else {
        return Err(format!("{} could not be parsed", pkg.full_name(PackageIndex::export(i))).into());
    };
    let file = args.get(3).ok_or("missing file argument")?;
    match sub {
        "export" => {
            let bytes = if swf { media::swf_export(&pkg, &o)? } else { media::sound_export(&pkg, &o)? };
            std::fs::write(file, &bytes)?;
            eprintln!("wrote {} bytes to {file}", bytes.len());
        }
        "import" => {
            let out = args.iter().position(|a| a == "-o").and_then(|p| args.get(p + 1)).ok_or("missing -o <out.upk>")?;
            let bytes = std::fs::read(file)?;
            if swf {
                media::swf_import(&mut pkg, &mut o, &bytes)?;
            } else {
                media::sound_import(&mut pkg, &mut o, &bytes)?;
            }
            save_with_export(&mut pkg, i, &o, out)?;
        }
        _ => return Err(format!("unknown subcommand {sub}").into()),
    }
    Ok(())
}

/// `upk anim info|verify`.
fn cmd_anim(args: &[String]) -> Res {
    use tempest_assets::anim;
    use tempest_assets::object::Parsed;
    match args[0].as_str() {
        "info" => {
            let path = &args[1];
            let db = load_db(&script_dir(args, path))?;
            let pkg = PackageFile::open(path)?.load()?;
            let layout = package_layout(&pkg);
            let i = find_export(&pkg, args.get(2).ok_or("missing export")?)?;
            let Parsed::Object(o) = parse_export(&db, &pkg, layout, i, &pkg.export_data[i]) else {
                return Err("not a decoded object".into());
            };
            let h = anim::header(&pkg, &o);
            let stream = anim::stream(&o).ok_or("not an AnimSequence")?;
            let a = anim::decode(&h, stream)?;
            println!("{}: {} frames, {:.3} s, {:?} {:?} rotations, {:?} translations, {} tracks, {} bytes", pkg.object_path(PackageIndex::export(i)), h.num_frames, h.length, h.key_format, h.rot_format, h.trans_format, a.tracks.len(), stream.len());
            for (t, tr) in a.tracks.iter().enumerate() {
                println!("  track {t:3}: {:3} translation keys, {:3} rotation keys", tr.trans.len(), tr.rot.len());
            }
            Ok(())
        }
        "verify" => {
            let mut files: Vec<PathBuf> = Vec::new();
            let mut skip = false;
            for a in &args[1..] {
                if std::mem::take(&mut skip) {
                    continue;
                }
                if a == "-I" {
                    skip = true;
                    continue;
                }
                let p = Path::new(a);
                if p.is_dir() {
                    let mut v: Vec<PathBuf> = std::fs::read_dir(p)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("upk"))).collect();
                    v.sort();
                    files.extend(v);
                } else if !a.starts_with('-') {
                    files.push(p.to_path_buf());
                }
            }
            let first = files.first().ok_or("no packages")?.to_string_lossy().to_string();
            let db = load_db(&script_dir(args, &first))?;
            let (mut total, mut same, mut other_format, mut failed) = (0usize, 0usize, 0usize, 0usize);
            let mut formats: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for f in &files {
                let Ok(pkg) = PackageFile::open(f).and_then(|pf| pf.load()) else { continue };
                let layout = package_layout(&pkg);
                for i in 0..pkg.exports.len() {
                    if !pkg.class_name_of(PackageIndex::export(i)).eq_ignore_ascii_case("AnimSequence") {
                        continue;
                    }
                    let Parsed::Object(o) = parse_export(&db, &pkg, layout, i, &pkg.export_data[i]) else { continue };
                    let Some(stream) = anim::stream(&o) else { continue };
                    total += 1;
                    let h = anim::header(&pkg, &o);
                    *formats.entry(format!("{:?} {:?} {:?}", h.key_format, h.rot_format, h.trans_format)).or_default() += 1;
                    match anim::decode(&h, stream) {
                        Ok(a) => {
                            if h.key_format == anim::KeyFormat::VariableKeyLerp && h.rot_format == anim::Acf::Float96NoW && h.trans_format == anim::Acf::None {
                                let (bytes, offsets) = anim::encode(&a);
                                if bytes == stream && offsets == h.offsets {
                                    same += 1;
                                } else {
                                    failed += 1;
                                    if failed <= 10 {
                                        let at = bytes.iter().zip(stream).position(|(a, b)| a != b).unwrap_or(bytes.len().min(stream.len()));
                                        let track = h.offsets.chunks_exact(4).position(|t| t[0] as usize > at || t[2] as usize > at).unwrap_or(0);
                                        eprintln!("differs: {} {} at byte {at} of {}/{} (offsets equal: {}), near track {track}: ours {:02x?} game {:02x?}", f.display(), pkg.object_path(PackageIndex::export(i)), bytes.len(), stream.len(), offsets == h.offsets, &bytes[at.saturating_sub(4)..(at + 12).min(bytes.len())], &stream[at.saturating_sub(4)..(at + 12).min(stream.len())]);
                                    }
                                }
                            } else {
                                other_format += 1;
                            }
                        }
                        Err(e) => {
                            failed += 1;
                            if failed <= 10 {
                                eprintln!("cannot decode: {} {}: {e}", f.display(), pkg.object_path(PackageIndex::export(i)));
                            }
                        }
                    }
                }
            }
            for (k, n) in &formats {
                eprintln!("  {n:6}  {k}");
            }
            eprintln!("{total} sequences in {} packages: {same} re-encoded byte-identical, {other_format} decoded (other formats), {failed} failed", files.len());
            if failed > 0 {
                return Err(format!("{failed} sequences failed").into());
            }
            Ok(())
        }
        "export" | "import" => {
            // upk anim export <pkg> <seq> <out.glb> [--mesh <idx|path>]
            // upk anim import <pkg> <seq> <file.glb> -o <out.upk> [--mesh <idx|path>] [--anim N] [--fps F]
            use tempest_assets::anim_ops;
            use tempest_assets::object::Native;
            let path = &args[1];
            let db: &'static ClassDb = Box::leak(Box::new(load_db(&script_dir(args, path))?));
            let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|p| args.get(p + 1)).cloned();
            let mut ed = tempest_assets::edit::Editor::open(db, path)?;
            let i = ed.find(args.get(2).ok_or("missing sequence")?)?;
            let o = ed.object(i)?.clone();
            let h = anim::header(&ed.pkg, &o);
            let a = anim::decode(&h, anim::stream(&o).ok_or("not an AnimSequence")?)?;
            let set_idx = ed.pkg.exports[i].outer.export_index().ok_or("the sequence is not in an AnimSet")?;
            let set = ed.object(set_idx)?.clone();
            let (binding, preview) = anim_ops::binding_of(&ed.pkg, &set);
            let mesh_i = match get("--mesh") {
                Some(m) => ed.find(&m)?,
                None => anim_ops::mesh_candidates(db, &ed.pkg, &binding, preview.as_deref()).first().map(|c| c.0).ok_or("no skeletal mesh in the package matches the animation's bones (use --mesh)")?,
            };
            let mesh = ed.object(mesh_i)?.clone();
            if !matches!(mesh.native, Native::SkeletalMesh(_)) {
                return Err("--mesh is not a skeletal mesh".into());
            }
            let g = tempest_assets::mesh_ops::geometry(&ed.pkg, &mesh, 0)?;
            let name = ed.pkg.object_name(PackageIndex::export(i));
            eprintln!("mesh {} ({} bones), {} tracks, {} frames", ed.pkg.object_path(PackageIndex::export(mesh_i)), g.bones.len(), a.tracks.len(), a.num_frames);
            if args[0] == "export" {
                let out = args.get(3).ok_or("missing output")?;
                let ga = anim_ops::gltf_anim(&name, &a, &binding, &g.bones);
                let bytes = if out.to_ascii_lowercase().ends_with(".fbx") { tempest_assets::mesh_fbx::write_fbx_anims(&name, &g, &[ga])? } else { tempest_assets::mesh_ops::write_glb_anims(&name, &g, &[ga])? };
                std::fs::write(out, &bytes)?;
                eprintln!("wrote {} bytes to {out}", bytes.len());
                return Ok(());
            }
            let file = args.get(3).ok_or("missing input file")?;
            let out = get("-o").ok_or("missing -o <out.upk>")?;
            let fps = get("--fps").and_then(|f| f.parse().ok()).unwrap_or(if a.num_frames > 1 && a.length > 0.0 { (a.num_frames - 1) as f32 / a.length } else { 30.0 });
            let bytes = std::fs::read(file)?;
            let which = get("--anim").and_then(|n| n.parse().ok());
            let fa = if file.to_ascii_lowercase().ends_with(".fbx") { tempest_assets::mesh_fbx::read_fbx_anim(&bytes, which, fps)? } else { anim_ops::read_gltf(Path::new(file), &bytes, which, fps)? };
            let (frames, missing) = anim_ops::retarget(&fa, &g.bones);
            if !missing.is_empty() {
                eprintln!("{} bones not in the file keep their reference pose: {}", missing.len(), missing.iter().take(12).cloned().collect::<Vec<_>>().join(", "));
            }
            let tracks = anim_ops::tracks_from_locals(&frames, &binding, &g.bones, Some(&a));
            let new = anim::Anim { num_frames: frames.len(), length: fa.duration, tracks };
            anim_ops::write_sequence(&mut ed, i, &new)?;
            ed.save(&out)?;
            eprintln!("{} frames, {:.3} s at {fps:.1} fps -> {out}", new.num_frames, new.length);
            Ok(())
        }
        "compare" => {
            // upk anim compare <a.upk> <b.upk> <seq>: largest rotation (degrees)
            // and translation (cm) difference of every track at every frame.
            let db = load_db(&script_dir(args, &args[1]))?;
            let load = |p: &str| -> Result<anim::Anim, Box<dyn std::error::Error>> {
                let pkg = PackageFile::open(p)?.load()?;
                let i = find_export(&pkg, args.get(3).ok_or("missing sequence")?)?;
                let Parsed::Object(o) = parse_export(&db, &pkg, package_layout(&pkg), i, &pkg.export_data[i]) else { return Err("not decoded".into()) };
                Ok(anim::decode(&anim::header(&pkg, &o), anim::stream(&o).ok_or("not an AnimSequence")?)?)
            };
            let (a, b) = (load(&args[1])?, load(&args[2])?);
            let (mut rmax, mut tmax, mut worst) = (0f32, 0f32, 0usize);
            for f in 0..a.num_frames.min(b.num_frames) {
                for (t, (x, y)) in a.tracks.iter().zip(&b.tracks).enumerate() {
                    let ((rx, tx), (ry, ty)) = (x.sample(f as f32), y.sample(f as f32));
                    if let (Some(p), Some(q)) = (rx, ry) {
                        let d = (p[0] * q[0] + p[1] * q[1] + p[2] * q[2] + p[3] * q[3]).abs().min(1.0);
                        let ang = 2.0 * d.acos().to_degrees();
                        if ang > rmax {
                            rmax = ang;
                            worst = t;
                        }
                    }
                    if let (Some(p), Some(q)) = (tx, ty) {
                        tmax = tmax.max(((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt());
                    }
                }
            }
            println!("frames {} / {}, tracks {} / {}: max rotation difference {rmax:.4}° (track {worst}), max translation difference {tmax:.4} cm", a.num_frames, b.num_frames, a.tracks.len(), b.tracks.len());
            if let Some(t) = args.iter().position(|x| x == "--track").and_then(|p| args.get(p + 1)).and_then(|v| v.parse::<usize>().ok()) {
                let errs: Vec<String> = (0..a.num_frames.min(b.num_frames)).filter_map(|f| {
                    let (p, q) = (a.tracks[t].sample(f as f32).0?, b.tracks[t].sample(f as f32).0?);
                    let d = 2.0 * (p[0] * q[0] + p[1] * q[1] + p[2] * q[2] + p[3] * q[3]).abs().min(1.0).acos().to_degrees();
                    (d > 0.5).then(|| format!("{f}:{d:.1}"))
                }).collect();
                println!("track {t}: frames over 0.5°: {}", errs.join(" "));
            }
            if args.iter().any(|x| x == "--tracks") {
                let mut per: Vec<(f32, usize)> = (0..a.tracks.len().min(b.tracks.len())).map(|t| {
                    let m = (0..a.num_frames.min(b.num_frames)).filter_map(|f| {
                        let (p, q) = (a.tracks[t].sample(f as f32).0?, b.tracks[t].sample(f as f32).0?);
                        Some(2.0 * (p[0] * q[0] + p[1] * q[1] + p[2] * q[2] + p[3] * q[3]).abs().min(1.0).acos().to_degrees())
                    }).fold(0f32, f32::max);
                    (m, t)
                }).collect();
                per.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap());
                let over = |d: f32| per.iter().filter(|p| p.0 > d).count();
                println!("tracks over 1°: {}, over 5°: {}, over 20°: {}; worst: {:?}", over(1.0), over(5.0), over(20.0), per.iter().take(8).map(|(d, t)| format!("{t}:{d:.1}")).collect::<Vec<_>>());
            }
            Ok(())
        }
        _ => Err("usage: upk anim info|verify|export|import|compare".into()),
    }
}

fn cmd_mesh(args: &[String]) -> Res {
    use tempest_assets::mesh_ops;
    use tempest_assets::object::{Native, Parsed};
    let sub = args[0].as_str();
    let path = &args[1];
    let dir = script_dir(args, path);
    let db = load_db(&dir)?;
    let pf = PackageFile::open(path)?;
    let pkg = pf.load()?;
    let layout = package_layout(&pkg);
    let i = find_export(&pkg, args.get(2).ok_or("missing export")?)?;
    let Parsed::Object(o) = parse_export(&db, &pkg, layout, i, &pkg.export_data[i]) else {
        return Err(format!("{} could not be parsed", pkg.full_name(PackageIndex::export(i))).into());
    };
    if !matches!(o.native, Native::StaticMesh(_) | Native::SkeletalMesh(_)) {
        return Err(format!("{} is not a decoded static or skeletal mesh", pkg.full_name(PackageIndex::export(i))).into());
    }
    let name = pkg.object_name(PackageIndex::export(i));
    match sub {
        "info" => {
            let mut out = String::new();
            let d = Dumper::new(&pkg);
            out.push_str(&d.export_line(i));
            out.push('\n');
            d.object(&o, &mut out);
            print!("{out}");
            for lod in 0..mesh_ops::lod_count(&o) {
                match mesh_ops::geometry(&pkg, &o, lod) {
                    Ok(g) => println!("  lod {lod} geometry: {} vertices, {} triangles, {} sections{}", g.positions.len(), g.indices.len() / 3, g.sections.len(), if g.bone_names.is_empty() { String::new() } else { format!(", {} bones", g.bone_names.len()) }),
                    Err(e) => println!("  lod {lod}: {e}"),
                }
            }
        }
        "export" => {
            let out = args.get(3).ok_or("missing output file")?;
            let lod = args.iter().position(|a| a == "--lod").and_then(|p| args.get(p + 1)).and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut g = mesh_ops::geometry(&pkg, &o, lod)?;
            if args.iter().any(|a| a == "--no-skin") {
                g.bones.clear();
            }
            if !args.iter().any(|a| a == "--no-textures") && !out.to_ascii_lowercase().ends_with(".obj") {
                let src = tempest_assets::texcache::TextureSource::open(&dir)?;
                let pkg_name = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let mut cache = tempest_assets::material_ops::PackageCache::new(&db, &dir);
                cache.insert(&pkg_name, pkg.clone());
                let mut png_cache = std::collections::HashMap::new();
                for w in mesh_ops::attach_materials(&mut g, &mut cache, &src, &pkg_name, PackageIndex::export(i), None, &mut png_cache) {
                    eprintln!("texture skipped: {w}");
                }
                eprintln!("{} materials, {} textures embedded", g.materials.len(), g.images.len());
            }
            let lower = out.to_ascii_lowercase();
            let bytes = if lower.ends_with(".obj") {
                mesh_ops::write_obj(&name, &g).into_bytes()
            } else if lower.ends_with(".fbx") {
                tempest_assets::mesh_fbx::write_fbx(&name, &g)?
            } else {
                mesh_ops::write_glb(&name, &g)?
            };
            std::fs::write(out, &bytes)?;
            eprintln!("wrote {} bytes to {out} ({} vertices, {} triangles)", bytes.len(), g.positions.len(), g.indices.len() / 3);
        }
        "import" => {
            let input = args.get(3).ok_or("missing input mesh file")?;
            let out = out_arg(args)?;
            let lod = args.iter().position(|a| a == "--lod").and_then(|p| args.get(p + 1)).and_then(|v| v.parse().ok()).unwrap_or(0);
            let bytes = std::fs::read(input)?;
            let mut o = o;
            let mut pkg = pkg;
            let report = tempest_assets::mesh_import::import(&pkg, &mut o, Path::new(input), &bytes, lod)?;
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            eprintln!("imported {} vertices, {} triangles, {} sections{}", report.vertices, report.triangles, report.sections, if report.chunks > 0 { format!(", {} chunks", report.chunks) } else { String::new() });
            save_with_export(&mut pkg, i, &o, &out)?;
        }
        _ => return Err(format!("unknown mesh subcommand {sub}").into()),
    }
    Ok(())
}

fn cmd_native_debug(path: &str, what: &str, args: &[String]) -> Res {
    use tempest_assets::object::Parsed;
    use tempest_unrealscript::objects::read_object_header;
    let db = load_db(&script_dir(args, path))?;
    let pf = PackageFile::open(path)?;
    let pkg = pf.load()?;
    let layout = package_layout(&pkg);
    let i = find_export(&pkg, what)?;
    let data = &pkg.export_data[i];
    let (opts, _, class_name) = tempest_assets::object::header_options(&db, &pkg, i);
    let mut r = tempest_upk::Reader::new(data);
    let header = read_object_header(&mut r, &pkg, opts)?;
    let tail = &data[r.pos()..];
    println!("{}: header {} bytes, native {} bytes", pkg.full_name(PackageIndex::export(i)), r.pos(), tail.len());
    let props = match parse_export(&db, &pkg, layout, i, data) {
        Parsed::Object(o) => o.properties,
        _ => Vec::new(),
    };
    let _ = header;
    print!("{}", tempest_assets::object::native_debug(&db, &class_name, &props, &pkg, tail));
    let n = tail.len().min(96);
    let hex: Vec<String> = tail[..n].iter().map(|b| format!("{b:02x}")).collect();
    println!("head: {}", hex.join(" "));
    Ok(())
}

fn out_arg(args: &[String]) -> Res2<String> {
    args.iter().position(|a| a == "-o").and_then(|p| args.get(p + 1)).cloned().ok_or_else(|| "missing -o <out.upk>".into())
}

type Res2<T> = Result<T, Box<dyn std::error::Error>>;

fn cmd_prop(args: &[String]) -> Res {
    use tempest_assets::edit::Editor;
    let sub = args[0].as_str();
    let path = &args[1];
    let db = load_db(&script_dir(args, path))?;
    let mut ed = Editor::open(&db, path)?;
    let i = ed.find(args.get(2).ok_or("missing export")?)?;
    match sub {
        "get" => {
            let p = args.get(3).filter(|a| !a.starts_with('-')).map(|s| s.as_str()).unwrap_or("");
            println!("{}", ed.get(i, p)?);
        }
        "set" => {
            let out = out_arg(args)?;
            let rest: Vec<&String> = args[3..].iter().take_while(|a| *a != "-o").collect();
            if rest.len() < 2 || !rest.len().is_multiple_of(2) {
                return Err("expected <Prop.Path> <value> pairs".into());
            }
            for pair in rest.chunks(2) {
                ed.set(i, pair[0], pair[1])?;
                eprintln!("{} = {}", pair[0], ed.get(i, pair[0])?);
            }
            ed.save(&out)?;
            eprintln!("wrote {out}");
        }
        _ => return Err(format!("unknown prop subcommand {sub}").into()),
    }
    Ok(())
}

fn cmd_obj(args: &[String]) -> Res {
    use tempest_assets::edit::Editor;
    let sub = args[0].as_str();
    let path = &args[1];
    let db = load_db(&script_dir(args, path))?;
    let out = out_arg(args)?;
    match sub {
        "rename" => {
            let mut ed = Editor::open(&db, path)?;
            let i = ed.find(args.get(2).ok_or("missing export")?)?;
            ed.rename(i, args.get(3).ok_or("missing new name")?)?;
            ed.save(&out)?;
        }
        "delete" => {
            let mut ed = Editor::open(&db, path)?;
            let targets: Vec<&String> = args[2..].iter().take_while(|a| *a != "-o").collect();
            for t in targets {
                let i = ed.find(t)?;
                let n = ed.delete(i)?;
                eprintln!("deleted {t} ({n} references cleared)");
            }
            ed.save(&out)?;
        }
        "copy" => {
            let dst_path = args.get(3).ok_or("missing destination package")?;
            let mut src = Editor::open(&db, path)?;
            let mut dst = Editor::open(&db, dst_path)?;
            let i = src.find(args.get(2).ok_or("missing export")?)?;
            let deep = !args.iter().any(|a| a == "--shallow");
            let outer = match args.iter().position(|a| a == "--outer").and_then(|p| args.get(p + 1)) {
                Some(o) => Some(PackageIndex::export(dst.find(o)?)),
                None if args.iter().any(|a| a == "--top") => Some(PackageIndex::NONE),
                None => None,
            };
            let (idx, warnings) = dst.copy_from(&mut src, i, outer, deep)?;
            for w in warnings {
                eprintln!("warning: {w}");
            }
            eprintln!("copied as export {} {}", idx.export_index().unwrap(), dst.pkg.full_name(idx));
            dst.save(&out)?;
        }
        "replace-with" => {
            // upk obj replace-with <dst.upk> <idx|path> <src.upk> <idx|path> -o <out.upk> [--shallow]
            let src_path = args.get(3).ok_or("missing source package")?;
            let mut dst = Editor::open(&db, path)?;
            let mut src = Editor::open(&db, src_path)?;
            let i = dst.find(args.get(2).ok_or("missing export")?)?;
            let j = src.find(args.get(4).ok_or("missing source export")?)?;
            let mode = if args.iter().any(|a| a == "--shallow") { tempest_assets::edit::CopyMode::Import } else { tempest_assets::edit::CopyMode::Deep };
            let mut warnings = dst.replace_with(&mut src, j, i, mode)?;
            if let Ok(o) = dst.object(i) {
                let mut o = o.clone();
                warnings.extend(tempest_assets::mesh_import::conform_skeletal(&dst.pkg, &mut o));
                dst.replace_object(i, o)?;
            }
            for w in warnings {
                eprintln!("warning: {w}");
            }
            eprintln!("replaced {} with {}", dst.pkg.full_name(PackageIndex::export(i)), src.pkg.full_name(PackageIndex::export(j)));
            dst.save(&out)?;
        }
        _ => return Err(format!("unknown obj subcommand {sub}").into()),
    }
    eprintln!("wrote {out}");
    Ok(())
}

fn cmd_deps(path: &str, what: &str, args: &[String]) -> Res {
    use tempest_assets::edit::{referrers, Editor};
    use tempest_assets::object::Parsed;
    use tempest_assets::visit::references;
    let db = load_db(&script_dir(args, path))?;
    let mut ed = Editor::open(&db, path)?;
    let i = ed.find(what)?;
    println!("{}", ed.pkg.full_name(PackageIndex::export(i)));
    let e = ed.pkg.exports[i].clone();
    println!("  class {}  outer {}  archetype {}", ed.pkg.object_path(e.class), ed.pkg.object_path(e.outer), ed.pkg.object_path(e.archetype));
    let refs = match ed.parsed(i)? {
        Parsed::Object(o) => references(o),
        _ => Vec::new(),
    };
    println!("references ({}):", refs.len());
    for r in refs {
        println!("  {}{}", ed.pkg.full_name(r), if r.is_import() { "  (import)" } else { "" });
    }
    let back = referrers(&mut ed, i);
    println!("referenced by ({}):", back.len());
    for j in back {
        println!("  {}", ed.pkg.full_name(PackageIndex::export(j)));
    }
    Ok(())
}

fn cmd_replace(args: &[String]) -> Res {
    use tempest_assets::batch;
    use tempest_assets::edit::Editor;
    let path = &args[0];
    let db = load_db(&script_dir(args, path))?;
    let mut ed = Editor::open(&db, path)?;
    let names = args.iter().any(|a| a == "--names");
    let dry = args.iter().any(|a| a == "--dry-run");
    let matches = batch::find(&mut ed, &args[1], &args[2], names);
    for m in &matches {
        println!("{:<6} {} {} : {} -> {}", m.index, m.object, m.prop.as_deref().unwrap_or("(name)"), m.current, m.replacement);
    }
    println!("{} matches", matches.len());
    if dry || matches.is_empty() {
        return Ok(());
    }
    let out = out_arg(args)?;
    let errors = batch::replace_all(&mut ed, &matches);
    for (m, e) in &errors {
        eprintln!("failed: {} {}: {e}", m.object, m.prop.as_deref().unwrap_or("(name)"));
    }
    ed.save(&out)?;
    eprintln!("wrote {out} ({} replaced, {} failed)", matches.len() - errors.len(), errors.len());
    Ok(())
}

fn cmd_batch_import(args: &[String]) -> Res {
    use tempest_assets::batch;
    let cooked = PathBuf::from(&args[0]);
    let files_dir = PathBuf::from(&args[1]);
    let dry = args.iter().any(|a| a == "--dry-run");
    let recursive = args.iter().any(|a| a == "-r");
    let out_dir = args.iter().position(|a| a == "-o").and_then(|p| args.get(p + 1)).map(PathBuf::from);
    let db = load_db(&cooked)?;
    let mut packages: Vec<(String, PathBuf)> = Vec::new();
    for e in std::fs::read_dir(&cooked)?.flatten() {
        let p = e.path();
        let ext = p.extension().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if ext == "upk" || ext == "u" {
            packages.push((p.file_stem().unwrap().to_string_lossy().to_string(), p));
        }
    }
    let files = batch::collect_files(&files_dir, recursive);
    let mut lookup = batch::scan_lookup(&packages);
    let entries = if dry { batch::plan(&db, &packages, &files, &mut lookup) } else { batch::run(&db, &packages, &files, &mut lookup, out_dir.as_deref(), None, &mut |done, total, file| eprintln!("[{done}/{total}] {file}")) };
    for e in &entries {
        println!("{} {} : {}", if e.ok { "ok  " } else { "FAIL" }, e.file.file_name().unwrap().to_string_lossy(), e.message);
    }
    let ok = entries.iter().filter(|e| e.ok).count();
    println!("{ok} ok, {} failed{}", entries.len() - ok, if dry { " (dry run)" } else { "" });
    Ok(())
}

/// `upk server strip <cooked-dir> -o <out-dir> [options]`.
fn cmd_server(args: &[String]) -> Res {
    use tempest_assets::server::{convert_dir, package_names, Selection};
    if args.first().map(|s| s.as_str()) != Some("strip") {
        return Err("usage: upk server strip <cooked-dir> -o <out-dir> [options]".into());
    }
    let next = |i: &mut usize, flag: &str| -> Result<String, Box<dyn std::error::Error>> {
        *i += 1;
        args.get(*i).cloned().ok_or_else(|| format!("{flag} expects a value").into())
    };
    let mut src: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut keep_from: Option<PathBuf> = None;
    let mut report_path: Option<PathBuf> = None;
    let mut selection = Selection::default();
    let mut dry_run = false;
    let mut in_place = false;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-o" | "--out" => out = Some(PathBuf::from(next(&mut i, flag)?)),
            "--keep-from" => keep_from = Some(PathBuf::from(next(&mut i, flag)?)),
            "--keep" => selection.keep.push(next(&mut i, flag)?),
            "--drop" => selection.drop.push(next(&mut i, flag)?),
            "--report" => report_path = Some(PathBuf::from(next(&mut i, flag)?)),
            "-j" => par::set_jobs(next(&mut i, flag)?.parse()?),
            "--keep-client-only" => selection.keep_client_only = true,
            "--dry-run" => dry_run = true,
            "--in-place" => in_place = true,
            a if a.starts_with('-') => return Err(format!("unknown option {a}").into()),
            a => src = Some(PathBuf::from(a)),
        }
        i += 1;
    }
    let src = src.ok_or("upk server strip: no cooked directory given")?;
    let out = match out {
        Some(o) => o,
        None if in_place => src.clone(),
        None if dry_run => PathBuf::new(),
        None => return Err("upk server strip: -o <out-dir> is required (or --dry-run / --in-place)".into()),
    };
    if let Some(dir) = &keep_from {
        selection.keep.extend(package_names(dir)?);
        eprintln!("keep list: {} packages from {}", selection.keep.len(), dir.display());
    }
    let t = std::time::Instant::now();
    let db = load_db(&src)?;
    let report = convert_dir(&db, &src, (!dry_run).then_some(out.as_path()), &selection)?;
    let s = report.stripped;
    let (converted, dropped, unchanged) = report.counts();
    println!(
        "{} packages converted for a dedicated server: {converted} changed, {unchanged} already like that, {dropped} left out",
        report.kept + dropped
    );
    println!(
        "  textures {}, meshes {}, components {}, sound waves {}, shader maps {}",
        s.textures, s.meshes, s.components, s.sounds, s.shader_caches
    );
    let pct = if report.before > 0 { 100.0 * report.after as f64 / report.before as f64 } else { 0.0 };
    println!(
        "  {:.2} GB -> {:.2} GB ({:.0}%), {} left out of the build",
        report.before as f64 / 1e9,
        report.after as f64 / 1e9,
        pct,
        human_bytes(report.dropped_bytes)
    );
    if let Some(r) = &report_path {
        let json = serde_json::json!({
            "source": src.display().to_string(),
            "kept": report.kept,
            "dropped": report.dropped,
            "dropped_bytes": report.dropped_bytes,
            "before": report.before,
            "after": report.after,
            "stripped": {
                "textures": s.textures,
                "meshes": s.meshes,
                "components": s.components,
                "sound_waves": s.sounds,
                "shader_caches": s.shader_caches,
            },
            "packages": report.outcomes.iter().map(|o| serde_json::json!({
                "name": o.name,
                "before": o.before,
                "after": o.after,
                "verified": o.verified,
                "unchanged": o.unchanged,
                "note": o.note,
            })).collect::<Vec<_>>(),
        });
        std::fs::write(r, serde_json::to_string_pretty(&json)?)?;
        eprintln!("report: {}", r.display());
    }
    let fallbacks: Vec<_> = report.fallbacks().collect();
    for o in fallbacks.iter().take(10) {
        println!("  kept unchanged: {} ({})", o.name, o.note.as_deref().unwrap_or_default());
    }
    if !fallbacks.is_empty() {
        println!("{} package(s) were copied unchanged instead of stripped", fallbacks.len());
    }
    eprintln!("{:.1}s", t.elapsed().as_secs_f32());
    Ok(())
}

fn human_bytes(n: u64) -> String {
    match n {
        n if n >= 1_000_000_000 => format!("{:.2} GB", n as f64 / 1e9),
        n if n >= 1_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.1} kB", n as f64 / 1e3),
        n => format!("{n} B"),
    }
}

/// `upk delta create|apply|info|digest|verify|batch`.
fn cmd_delta(args: &[String]) -> Res {
    use tempest_assets::delta::{self, Base, Delta};
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|p| args.get(p + 1)).cloned();
    let positional: Vec<&String> = {
        let mut out = Vec::new();
        let mut skip = false;
        for a in &args[1..] {
            if skip {
                skip = false;
                continue;
            }
            if a == "-o" || a == "--target" || a == "-I" || a == "-j" || a == "--shared" || a == "--share-min" {
                skip = true;
                continue;
            }
            if a.starts_with("--") {
                continue;
            }
            out.push(a);
        }
        out
    };
    // Shared object files: `--shared <dir>` writes them there (a mod's `shared/`),
    // `--share` embeds them; `--share-min <bytes>` sets the size (default 16 KiB).
    let share_dir = get("--shared");
    let share_min = if share_dir.is_some() || args.iter().any(|a| a == "--share") {
        Some(get("--share-min").and_then(|v| v.parse().ok()).unwrap_or(delta::SHARE_MIN))
    } else {
        None
    };
    // `--fast`: zstd instead of LZMA (much faster to make, bigger).
    let compression = if args.iter().any(|a| a == "--fast") { delta::Compression::Fast } else { delta::Compression::Small };
    let opts = delta::CreateOptions { share_min, compression, ..Default::default() };
    let game_path = |file: &str| -> String {
        get("--target").unwrap_or_else(|| format!("ChaosGame/CookedPCConsole/{}", Path::new(file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()))
    };
    // The class database: `-I`, else the first of the given packages' folders
    // that holds script packages (an edited copy often sits outside the game).
    let db_dir = |files: &[&str]| -> PathBuf {
        if let Some(i) = args.iter().position(|a| a == "-I") {
            if let Some(d) = args.get(i + 1) {
                return PathBuf::from(d);
            }
        }
        let dirs: Vec<PathBuf> = files.iter().map(|f| Path::new(f).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))).collect();
        // A cooked folder has Core; a folder with a stray script package only comes second.
        if let Some(d) = dirs.iter().find(|d| d.join("Core.upk").is_file()) {
            return d.clone();
        }
        if let Some(d) = dirs.iter().find(|d| ClassDb::script_packages_in(d).map(|v| !v.is_empty()).unwrap_or(false)) {
            return d.clone();
        }
        script_dir(args, files.first().copied().unwrap_or("."))
    };
    // Marshal files (`assembly.dat`, `Lang_*.dat`) take the row-delta path.
    let is_dat = |p: &str| p.to_ascii_lowercase().ends_with(".dat");
    let subject = match args[0].as_str() {
        "create" | "verify" => positional.get(1).map(|s| s.as_str()),
        "apply" | "digest" => positional.first().map(|s| s.as_str()),
        _ => None,
    };
    if subject.is_some_and(is_dat) {
        return cmd_delta_mcts(args, &positional, &get, &game_path);
    }
    // Wwise file packages: changed entries, bank objects and media.
    if subject.is_some_and(|p| p.to_ascii_lowercase().ends_with(".pck")) {
        return cmd_delta_pck(args, &positional, &get, &game_path);
    }
    match args[0].as_str() {
        "info" => {
            let d = Delta::read(positional.first().ok_or("missing delta file")?)?;
            println!("kind: {}\ntarget: {}\npackage: {}", d.kind(), d.target(), d.header["package"].as_str().unwrap_or(""));
            let ops = d.ops();
            println!("{} operations, {} references, {} bytes of payload", ops.len(), d.header["refs"].as_array().map(|a| a.len()).unwrap_or(0), d.image.len());
            let shared = d.shared_hashes();
            if !shared.is_empty() {
                let bytes: usize = shared.iter().filter_map(|h| d.shared.get(h)).map(|b| b.len()).sum();
                println!("{} shared object files, {bytes} bytes", shared.len());
            }
            for op in ops {
                println!("  {:6} {} ({}){}{}", op.op, op.path, op.class, op.base.as_deref().map(|b| format!("  base {b}")).unwrap_or_default(), op.shared.as_deref().map(|h| format!("  shared {}", &h[..12.min(h.len())])).unwrap_or_default());
            }
            Ok(())
        }
        "digest" => {
            let pkg_path = positional.first().ok_or("missing package")?;
            let out = get("-o").ok_or("missing -o <digest.json>")?;
            let db = load_db(&db_dir(&[pkg_path]))?;
            let pkg = PackageFile::open(pkg_path)?.load()?;
            let t = std::time::Instant::now();
            let d = delta::digest(&db, &pkg);
            std::fs::write(&out, serde_json::to_vec(&d)?)?;
            eprintln!("{} objects digested in {:.2}s -> {out}", d["exports"].as_object().map(|m| m.len()).unwrap_or(0), t.elapsed().as_secs_f32());
            Ok(())
        }
        "create" => {
            let base_path = positional.first().ok_or("missing base")?;
            let edited_path = positional.get(1).ok_or("missing edited package")?;
            let out = get("-o").ok_or("missing -o <out.tdelta>")?;
            let db = load_db(&db_dir(&[edited_path, base_path]))?;
            let edited = PackageFile::open(edited_path)?.load()?;
            let t = std::time::Instant::now();
            let (d, warnings) = if base_path.to_ascii_lowercase().ends_with(".json") {
                let digest: serde_json::Value = serde_json::from_slice(&std::fs::read(base_path)?)?;
                delta::create_with(&db, Base::Digest(&digest), &edited, &game_path(edited_path), opts)?
            } else {
                let base = PackageFile::open(base_path)?.load()?;
                delta::create_with(&db, Base::Package(&base), &edited, &game_path(edited_path), opts)?
            };
            for w in &warnings {
                eprintln!("warning: {w}");
            }
            match &share_dir {
                Some(dir) => d.write_shared(&out, dir)?,
                None => d.write(&out)?,
            }
            let written = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            let ops = d.ops();
            let (adds, sets, dels) = ops.iter().fold((0, 0, 0), |(a, s, d), o| match o.op.as_str() { "add" => (a + 1, s, d), "set" | "patch" => (a, s + 1, d), _ => (a, s, d + 1) });
            eprintln!("{adds} added, {sets} changed, {dels} deleted objects; {written} bytes in {:.2}s -> {out}", t.elapsed().as_secs_f32());
            Ok(())
        }
        "apply" => {
            let target = positional.first().ok_or("missing target package")?;
            let deltas: Vec<Delta> = positional[1..].iter().map(Delta::read).collect::<Result<_, _>>()?;
            if deltas.is_empty() {
                return Err("no delta files given".into());
            }
            let out = get("-o").ok_or("missing -o <out.upk>")?;
            let strict = args.iter().any(|a| a == "--strict");
            let dir = db_dir(&[target]);
            let t = std::time::Instant::now();
            let db: &'static ClassDb = Box::leak(Box::new(load_db(&dir)?));
            let report = apply_deltas(db, &dir, target, None, &deltas, &out, &mut |_| {})?;
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            for d in &report.drift {
                eprintln!("drift: {d} was changed since the delta was made; the delta's version won");
            }
            for m in &report.merged {
                eprintln!("merged: {m}");
            }
            for c in &report.conflicts {
                eprintln!("conflict: {c} (the later delta's version won)");
            }
            eprintln!("{} added, {} replaced, {} deleted objects in {:.2}s -> {out}", report.added, report.replaced, report.deleted, t.elapsed().as_secs_f32());
            if strict && !report.drift.is_empty() {
                return Err(format!("{} objects drifted (--strict)", report.drift.len()).into());
            }
            Ok(())
        }
        "check" => {
            // What the last delta changes over the earlier ones: merged movies
            // and real conflicts, as JSON (the launcher's install prompt).
            let target = positional.first().ok_or("missing target package")?;
            let deltas: Vec<Delta> = positional[1..].iter().map(Delta::read).collect::<Result<_, _>>()?;
            if deltas.len() < 2 {
                return Err("give the installed delta(s), then the new one".into());
            }
            let dir = db_dir(&[target]);
            let db: &'static ClassDb = Box::leak(Box::new(load_db(&dir)?));
            let report = apply_deltas(db, &dir, target, None, &deltas, "", &mut |_| {})?;
            println!("{}", serde_json::json!({ "conflicts": report.conflicts, "merged": report.merged, "warnings": report.warnings }));
            Ok(())
        }
        // One delta per changed object (what a mod project keeps), joined and
        // applied again: the result must be the edited package, and splitting
        // it once more must give the same files.
        "split" => {
            use tempest_assets::split;
            let base_path = positional.first().ok_or("missing base")?;
            let edited_path = positional.get(1).ok_or("missing edited package")?;
            let dir = db_dir(&[edited_path, base_path]);
            let db: &'static ClassDb = Box::leak(Box::new(load_db(&dir)?));
            let base = PackageFile::open(base_path)?.load()?;
            let edited = PackageFile::open(edited_path)?.load()?;
            let make = |edited: &Package| -> Result<Vec<(String, Vec<u8>)>, Box<dyn std::error::Error>> {
                let (d, warnings) = delta::create_with(db, Base::Package(&base), edited, &game_path(edited_path), delta::CreateOptions { fast: true, ..Default::default() })?;
                for w in &warnings {
                    eprintln!("warning: {w}");
                }
                Ok(split::split(db, &d)?.iter().map(|p| (p.ops()[0].path.clone(), split::part_bytes(p))).collect())
            };
            let t = std::time::Instant::now();
            let mut parts = make(&edited)?;
            eprintln!("{} edits, {} bytes in {:.2}s", parts.len(), parts.iter().map(|p| p.1.len()).sum::<usize>(), t.elapsed().as_secs_f32());
            if let Some(out) = get("-o") {
                std::fs::create_dir_all(&out)?;
                for (k, (_, bytes)) in parts.iter().enumerate() {
                    std::fs::write(Path::new(&out).join(format!("{k:04}.tdelta")), bytes)?;
                }
            }
            if parts.is_empty() {
                return Ok(());
            }
            // Read back in another order: files of a folder have none.
            parts.sort_by(|a, b| a.1.cmp(&b.1));
            let t = std::time::Instant::now();
            let read: Vec<Delta> = parts.iter().map(|(_, b)| Delta::from_bytes(b)).collect::<Result<_, _>>()?;
            let joined = split::join(db, &read)?;
            let tmp = std::env::temp_dir().join(format!("tdelta-split-{}.upk", std::process::id()));
            let report = apply_deltas(db, &dir, base_path, None, &[joined], tmp.to_str().unwrap_or_default(), &mut |_| {})?;
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            let result = PackageFile::open(&tmp)?.load()?;
            let _ = std::fs::remove_file(&tmp);
            eprintln!("joined and applied in {:.2}s: {} added, {} replaced, {} deleted", t.elapsed().as_secs_f32(), report.added, report.replaced, report.deleted);
            let diffs = delta::compare(db, &edited, &result);
            for d in diffs.iter().take(20) {
                eprintln!("  {d}");
            }
            let mut again = make(&result)?;
            again.sort_by(|a, b| a.1.cmp(&b.1));
            let moved = parts.iter().zip(&again).filter(|(a, b)| a != b).count() + parts.len().abs_diff(again.len());
            eprintln!("{} objects differ, {moved} edits changed when split again", diffs.len());
            if diffs.is_empty() && moved == 0 { Ok(()) } else { Err("the package does not survive being split".into()) }
        }
        "verify" => {
            let base_path = positional.first().ok_or("missing base")?;
            let edited_path = positional.get(1).ok_or("missing edited package")?;
            let dir = db_dir(&[edited_path, base_path]);
            let db: &'static ClassDb = Box::leak(Box::new(load_db(&dir)?));
            let base = PackageFile::open(base_path)?.load()?;
            let edited = PackageFile::open(edited_path)?.load()?;
            let t = std::time::Instant::now();
            let (d, warnings) = delta::create_with(db, Base::Package(&base), &edited, &game_path(edited_path), opts)?;
            for w in &warnings {
                eprintln!("warning: {w}");
            }
            let bytes = d.to_bytes();
            if !d.shared.is_empty() {
                eprintln!("{} shared object files", d.shared.len());
            }
            let d = Delta::from_bytes(&bytes)?;
            eprintln!("delta: {} operations, {} bytes ({:.2}s)", d.ops().len(), bytes.len(), t.elapsed().as_secs_f32());
            let tmp = std::env::temp_dir().join(format!("tdelta-verify-{}.upk", std::process::id()));
            let t = std::time::Instant::now();
            let report = apply_deltas(db, &dir, base_path, None, &[d], tmp.to_str().unwrap_or_default(), &mut |_| {})?;
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            eprintln!("applied: {} added, {} replaced, {} deleted ({:.2}s)", report.added, report.replaced, report.deleted, t.elapsed().as_secs_f32());
            let result = PackageFile::open(&tmp)?.load()?;
            let _ = std::fs::remove_file(&tmp);
            let diffs = delta::compare(db, &edited, &result);
            if diffs.is_empty() {
                eprintln!("OK: the result matches the edited package ({} objects)", result.exports.len());
                Ok(())
            } else {
                for d in diffs.iter().take(50) {
                    eprintln!("  {d}");
                }
                Err(format!("{} objects differ", diffs.len()).into())
            }
        }
        "batch" => cmd_delta_batch(positional.first().ok_or("missing plan")?),
        _ => Err("usage: upk delta create|apply|info|digest|verify|batch".into()),
    }
}

/// `upk delta …` for Wwise `.pck` files: entries, bank objects and media.
fn cmd_delta_pck(args: &[String], positional: &[&String], get: &dyn Fn(&str) -> Option<String>, game_path: &dyn Fn(&str) -> String) -> Res {
    use tempest_assets::delta::Delta;
    use tempest_assets::wwise::akpk::Package;
    use tempest_assets::wwise::delta::{self as wdelta, Base};
    let load = |file: &str| -> Res2<Package> { Ok(Package::parse(&std::fs::read(file)?)?) };
    let report = |d: &Delta, bytes: usize| {
        let (a, c, del) = wdelta::counts(d);
        eprintln!("{a} added, {c} changed, {del} deleted; {bytes} bytes");
        for line in wdelta::describe(d, 40) {
            eprintln!("  {} {}", line["op"].as_str().unwrap_or(""), line["what"].as_str().unwrap_or(""));
        }
    };
    match args[0].as_str() {
        "digest" => {
            let file = positional.first().ok_or("missing file")?;
            let out = get("-o").ok_or("missing -o <digest.json>")?;
            std::fs::write(&out, serde_json::to_vec(&wdelta::digest(&load(file)?))?)?;
            eprintln!("digest -> {out}");
            Ok(())
        }
        "create" => {
            let base_path = positional.first().ok_or("missing base")?;
            let edited_path = positional.get(1).ok_or("missing edited file")?;
            let out = get("-o").ok_or("missing -o <out.tdelta>")?;
            let edited = load(edited_path)?;
            let d = if base_path.to_ascii_lowercase().ends_with(".json") {
                let digest: serde_json::Value = serde_json::from_slice(&std::fs::read(base_path)?)?;
                wdelta::create(Base::Digest(&digest), &edited, &game_path(edited_path))?
            } else {
                wdelta::create(Base::Package(&load(base_path)?), &edited, &game_path(edited_path))?
            };
            let bytes = d.to_bytes();
            std::fs::write(&out, &bytes)?;
            report(&d, bytes.len());
            eprintln!("-> {out}");
            Ok(())
        }
        "apply" => {
            let target = positional.first().ok_or("missing target file")?;
            let out = get("-o").ok_or("missing -o <out.pck>")?;
            let mut p = load(target)?;
            for path in &positional[1..] {
                let d = Delta::read(path)?;
                let r = wdelta::apply(&mut p, &d)?;
                for w in &r.warnings {
                    eprintln!("warning: {w}");
                }
                for x in &r.drift {
                    eprintln!("drift: {x} was changed since the delta was made; the delta's version won");
                }
                eprintln!("{path}: {} added, {} replaced, {} deleted", r.added, r.replaced, r.deleted);
            }
            std::fs::write(&out, p.to_bytes())?;
            eprintln!("-> {out}");
            Ok(())
        }
        "verify" => {
            let base_path = positional.first().ok_or("missing base")?;
            let edited_path = positional.get(1).ok_or("missing edited file")?;
            let mut base = load(base_path)?;
            let edited = load(edited_path)?;
            let t = std::time::Instant::now();
            let d = wdelta::create(Base::Package(&base), &edited, &game_path(edited_path))?;
            let bytes = d.to_bytes();
            let d = Delta::from_bytes(&bytes)?;
            report(&d, bytes.len());
            eprintln!("made in {:.2}s", t.elapsed().as_secs_f32());
            let r = wdelta::apply(&mut base, &d)?;
            eprintln!("applied: {} added, {} replaced, {} deleted", r.added, r.replaced, r.deleted);
            let diffs = wdelta::compare(&edited, &base);
            if diffs.is_empty() {
                let same = base.to_bytes() == std::fs::read(edited_path)?;
                eprintln!("OK: the result matches the edited package{}", if same { " byte for byte" } else { " (entries equal, layout differs)" });
                Ok(())
            } else {
                for x in diffs.iter().take(50) {
                    eprintln!("  {x}");
                }
                Err(format!("{} entries differ", diffs.len()).into())
            }
        }
        _ => Err("usage: upk delta create|apply|digest|verify <file.pck> …".into()),
    }
}

/// `upk delta …` for marshal files: rows keyed by the table's id column.
fn cmd_delta_mcts(args: &[String], positional: &[&String], get: &dyn Fn(&str) -> Option<String>, game_path: &dyn Fn(&str) -> String) -> Res {
    use tempest_assets::delta::Delta;
    use tempest_assets::mcts::delta::{self as mdelta, Base};
    use tempest_assets::mcts::{parse_obscured, write_obscured, Tokens};
    let tokens_for = |file: &str| Tokens::for_dir(Path::new(file).parent().unwrap_or(Path::new(".")));
    let load = |file: &str, tokens: &Tokens| -> Res2<tempest_assets::mcts::Marshal> { Ok(parse_obscured(&std::fs::read(file)?, tokens)?) };
    let counts = |d: &Delta| -> (usize, usize, usize) {
        let mut c = (0, 0, 0);
        for t in d.header["tables"].as_array().cloned().unwrap_or_default() {
            for op in t["ops"].as_array().cloned().unwrap_or_default() {
                match op["op"].as_str().unwrap_or("") {
                    "add" => c.0 += 1,
                    "set" => c.1 += 1,
                    _ => c.2 += 1,
                }
            }
        }
        c
    };
    match args[0].as_str() {
        "digest" => {
            let file = positional.first().ok_or("missing file")?;
            let out = get("-o").ok_or("missing -o <digest.json>")?;
            let tokens = tokens_for(file);
            let m = load(file, &tokens)?;
            std::fs::write(&out, serde_json::to_vec(&mdelta::digest(&tokens, &m))?)?;
            eprintln!("digest -> {out}");
            Ok(())
        }
        "create" => {
            let base_path = positional.first().ok_or("missing base")?;
            let edited_path = positional.get(1).ok_or("missing edited file")?;
            let out = get("-o").ok_or("missing -o <out.tdelta>")?;
            let tokens = tokens_for(edited_path);
            let edited = load(edited_path, &tokens)?;
            let d = if base_path.to_ascii_lowercase().ends_with(".json") {
                let digest: serde_json::Value = serde_json::from_slice(&std::fs::read(base_path)?)?;
                mdelta::create(&tokens, Base::Digest(&digest), &edited, &game_path(edited_path))?
            } else {
                let base = load(base_path, &tokens)?;
                mdelta::create(&tokens, Base::Marshal(&base), &edited, &game_path(edited_path))?
            };
            d.write(&out)?;
            let (a, s, del) = counts(&d);
            eprintln!("{a} added, {s} changed, {del} deleted rows, {} header fields; {} bytes -> {out}", d.header["header"].as_object().map(|m| m.len()).unwrap_or(0), d.to_bytes().len());
            Ok(())
        }
        "apply" => {
            let target = positional.first().ok_or("missing target file")?;
            let out = get("-o").ok_or("missing -o <out.dat>")?;
            let tokens = tokens_for(target);
            let mut m = load(target, &tokens)?;
            for p in &positional[1..] {
                let d = Delta::read(p)?;
                let r = mdelta::apply(&tokens, &mut m, &d)?;
                for w in &r.warnings {
                    eprintln!("warning: {w}");
                }
                for x in &r.drift {
                    eprintln!("drift: {x} was changed since the delta was made; the delta's version won");
                }
                eprintln!("{p}: {} added, {} replaced, {} deleted rows, {} header fields", r.added, r.replaced, r.deleted, r.header);
            }
            std::fs::write(&out, write_obscured(&m, &tokens))?;
            eprintln!("-> {out}");
            Ok(())
        }
        "verify" => {
            let base_path = positional.first().ok_or("missing base")?;
            let edited_path = positional.get(1).ok_or("missing edited file")?;
            let tokens = tokens_for(edited_path);
            let mut base = load(base_path, &tokens)?;
            let edited = load(edited_path, &tokens)?;
            let d = mdelta::create(&tokens, Base::Marshal(&base), &edited, &game_path(edited_path))?;
            let d = Delta::from_bytes(&d.to_bytes())?;
            let (a, s, del) = counts(&d);
            eprintln!("delta: {a} added, {s} changed, {del} deleted rows, {} bytes", d.to_bytes().len());
            let r = mdelta::apply(&tokens, &mut base, &d)?;
            eprintln!("applied: {} added, {} replaced, {} deleted", r.added, r.replaced, r.deleted);
            let diffs = mdelta::compare(&tokens, &edited, &base);
            if diffs.is_empty() {
                let same = write_obscured(&base, &tokens) == std::fs::read(edited_path)?;
                eprintln!("OK: the result matches the edited file{}", if same { " byte for byte" } else { " (rows equal, bytes differ)" });
                Ok(())
            } else {
                for x in diffs.iter().take(50) {
                    eprintln!("  {x}");
                }
                Err(format!("{} rows differ", diffs.len()).into())
            }
        }
        _ => Err("usage: upk delta create|apply|digest|verify <file.dat> …".into()),
    }
}

/// Apply deltas to a package file in order and write the result. A delta
/// that adds classes is applied in two passes, with the class database
/// reloaded in between so the new classes' objects decode; in that reload the
/// package stands in for the script package at `target` or at `replaces`
/// (the game's file when `target` is a copy elsewhere). `stage` hears
/// "open", "apply" and "save" as each begins.
fn apply_deltas(db: &'static ClassDb, script_dir: &Path, target: &str, replaces: Option<&Path>, deltas: &[tempest_assets::delta::Delta], out: &str, stage: &mut dyn FnMut(&str)) -> Res2<tempest_assets::delta::Applied> {
    Ok(tempest_assets::v3::apply_upk_deltas(db, script_dir, target, replaces, deltas, out, stage)?)
}

/// `upk v3 resolve <plan.json>` | `upk v3 inspect <manifest.json>`.
fn cmd_v3(args: &[String]) -> Res {
    match args[0].as_str() {
        "resolve" => {
            let plan = Path::new(&args[1]);
            let summary = tempest_assets::v3::resolve(plan, &mut |event| {
                println!("{event}");
            })?;
            if summary.errors > 0 {
                return Err(format!("{} target(s) failed to resolve", summary.errors).into());
            }
            Ok(())
        }
        "inspect" => {
            let manifest_path = Path::new(&args[1]);
            let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(manifest_path)?)?;
            let files = doc.get("files").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
            println!("v3 manifest: {} ({} file(s))", manifest_path.display(), files.len());
            if let Some(root) = doc.get("gameRoot").and_then(|v| v.as_str()) {
                println!("gameRoot: {root}");
            }
            for f in files {
                let virt = f.get("virtual").and_then(|v| v.as_str()).unwrap_or("");
                let target = f.get("target").and_then(|v| v.as_str()).unwrap_or("");
                let resolver = f.get("resolver").and_then(|v| v.as_str()).unwrap_or("");
                let exists = f.get("existsInGame").and_then(|v| v.as_bool()).unwrap_or(false);
                println!("  [{resolver}{}] {virt} -> {target}", if exists { "" } else { " NEW" });
            }
            Ok(())
        }
        other => Err(format!("unknown v3 subcommand '{other}' (expected resolve or inspect)").into()),
    }
}

/// `upk delta batch <plan.json>`: every file the launcher rebuilds, in one
/// process, so a folder's class database is loaded once. The plan is
/// `{"jobs": [{"base", "deltas": [...], "out", "dir", "game"}]}`: `dir` holds
/// the script packages (a marshal's token tables for `.dat` files), `game` is
/// the file `out` will replace. Jobs run in order; after one that added
/// classes the database is reloaded with its output in place of `game`.
/// Events are JSON lines on stdout: `progress` (`fraction` of the whole plan,
/// `job`, `stage`), `warning` / `drift` (`job`, `text`), then `done` or
/// `error` per job; a failed job does not stop the others.
fn cmd_delta_batch(plan_path: &str) -> Res {
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::sync::{Condvar, Mutex};
    use tempest_assets::delta::{Applied, Delta, SharedPrefetch};
    use tempest_assets::mcts::delta as mdelta;
    use tempest_assets::mcts::{parse_obscured, write_obscured, Tokens};
    // Shares of the plan: a job weighs its base file's size, a class database
    // load as much as a 64 MiB package (about as long on a warm disk).
    const DB_WEIGHT: f64 = 64.0 * 1024.0 * 1024.0;
    let stage_at = |stage: &str| match stage {
        "apply" => 0.3,
        "save" => 0.5,
        _ => 0.0,
    };
    let plan: serde_json::Value = serde_json::from_slice(&std::fs::read(plan_path)?)?;
    let jobs = plan["jobs"].as_array().cloned().unwrap_or_default();
    let field = |j: &serde_json::Value, k: &str| j[k].as_str().unwrap_or("").to_string();
    let is_dat = |p: &str| p.to_ascii_lowercase().ends_with(".dat");
    let is_pck = |p: &str| p.to_ascii_lowercase().ends_with(".pck");
    let sizes: Vec<f64> = jobs.iter().map(|j| std::fs::metadata(field(j, "base")).map(|m| m.len() as f64).unwrap_or(0.0).max(1024.0 * 1024.0)).collect();
    let db_dirs: HashSet<String> = jobs.iter().filter(|j| !is_dat(&field(j, "base")) && !is_pck(&field(j, "base"))).map(|j| field(j, "dir")).collect();
    let total = sizes.iter().sum::<f64>() + DB_WEIGHT * db_dirs.len() as f64;
    let emit = |v: serde_json::Value| println!("{v}");
    let delta_paths = |job: &serde_json::Value| -> Vec<String> { job["deltas"].as_array().map(|a| a.iter().filter_map(|d| d.as_str().map(String::from)).collect()).unwrap_or_default() };

    // The plan from the deltas' headers: the shared object files each job
    // reads, and the jobs that may add classes (they run alone: the jobs
    // after them decode against the classes as written).
    let headers: Vec<Vec<(String, Delta)>> = jobs.iter().map(|j| delta_paths(j).into_iter().filter_map(|p| Some((p.clone(), Delta::read_header(&p).ok()?))).collect()).collect();
    let files: Vec<Vec<(String, PathBuf)>> = headers.iter().map(|hs| hs.iter().flat_map(|(p, d)| d.shared_files(p)).collect()).collect();
    let alone: Vec<bool> = jobs.iter().zip(&headers).map(|(j, hs)| !is_dat(&field(j, "base")) && !is_pck(&field(j, "base")) && hs.iter().any(|(_, d)| !d.added_classes().is_empty())).collect();
    drop(headers);

    // Jobs run side by side (`parallel` in the plan, else 1): one applies its
    // deltas while another compresses and writes. Shared object files are
    // decoded on every core ahead of the ops applying them, once for the whole
    // batch, at most `sharedBudget` bytes of them (else 1 GiB) waiting.
    let parallel = plan["parallel"].as_u64().map(|n| n as usize).unwrap_or(1).clamp(1, 8);
    let budget = plan["sharedBudget"].as_u64().map(|n| n as usize).unwrap_or(1 << 30);
    let prefetch = std::sync::Arc::new(SharedPrefetch::new(&files, parallel, budget));

    struct Sched {
        next: usize,
        running: HashSet<usize>,
        alone_running: bool,
        finished: Vec<bool>,
        done: f64,
        stages: BTreeMap<usize, f64>,
    }
    let sched = Mutex::new(Sched { next: 0, running: HashSet::new(), alone_running: false, finished: vec![false; jobs.len()], done: 0.0, stages: BTreeMap::new() });
    let changed = Condvar::new();
    let progress = |job: usize, share: f64, stage: &str| {
        let mut s = sched.lock().unwrap();
        s.stages.insert(job, share);
        let fraction = (s.done + s.stages.values().sum::<f64>()) / total;
        emit(serde_json::json!({"event": "progress", "fraction": fraction.min(1.0), "job": job, "stage": stage}));
    };
    let dbs: Mutex<HashMap<String, &'static ClassDb>> = Mutex::new(HashMap::new());

    let run = |i: usize| -> Res2<Applied> {
        let job = &jobs[i];
        let (base, out, dir, game) = (field(job, "base"), field(job, "out"), field(job, "dir"), field(job, "game"));
        let deltas: Vec<Delta> = delta_paths(job)
            .iter()
            .map(|p| {
                let pf = prefetch.clone();
                Delta::read_lazy(p, move |file, hash| pf.take(file, hash))
            })
            .collect::<Result<_, _>>()?;
        let size = sizes[i];
        if is_dat(&base) {
            progress(i, 0.0, "open");
            let tokens = Tokens::for_dir(Path::new(&dir));
            let mut m = parse_obscured(&std::fs::read(&base)?, &tokens)?;
            progress(i, stage_at("apply") * size, "apply");
            let mut total = Applied::default();
            for d in &deltas {
                let r = mdelta::apply(&tokens, &mut m, d)?;
                total.added += r.added;
                total.replaced += r.replaced;
                total.deleted += r.deleted;
                total.drift.extend(r.drift);
                total.warnings.extend(r.warnings);
            }
            progress(i, stage_at("save") * size, "save");
            std::fs::write(&out, write_obscured(&m, &tokens))?;
            return Ok(total);
        }
        if is_pck(&base) {
            use tempest_assets::wwise::{akpk::Package, delta as wdelta};
            progress(i, 0.0, "open");
            let mut p = Package::parse(&std::fs::read(&base)?)?;
            progress(i, stage_at("apply") * size, "apply");
            let mut total = Applied::default();
            for d in &deltas {
                let r = wdelta::apply(&mut p, d)?;
                total.added += r.added;
                total.replaced += r.replaced;
                total.deleted += r.deleted;
                total.drift.extend(r.drift);
                total.warnings.extend(r.warnings);
            }
            progress(i, stage_at("save") * size, "save");
            std::fs::write(&out, p.to_bytes())?;
            return Ok(total);
        }
        let db = {
            let mut dbs = dbs.lock().unwrap();
            match dbs.get(&dir) {
                Some(&db) => db,
                None => {
                    progress(i, 0.0, "classes");
                    let db: &'static ClassDb = Box::leak(Box::new(load_db(Path::new(&dir))?));
                    sched.lock().unwrap().done += DB_WEIGHT;
                    dbs.insert(dir.clone(), db);
                    db
                }
            }
        };
        let adds_classes = deltas.iter().any(|d| d.added_classes().iter().any(|c| db.class(c).is_none()));
        let applied = apply_deltas(db, Path::new(&dir), &base, (!game.is_empty()).then(|| Path::new(&game)), &deltas, &out, &mut |stage| progress(i, stage_at(stage) * size, stage))?;
        if adds_classes {
            // The next packages decode against the classes as written.
            progress(i, size, "classes");
            let game_abs = std::fs::canonicalize(&game).ok();
            let mut files: Vec<PathBuf> = ClassDb::script_packages_in(&dir)?.into_iter().filter(|p| std::fs::canonicalize(p).ok() != game_abs).collect();
            files.push(PathBuf::from(&out));
            dbs.lock().unwrap().insert(dir.clone(), Box::leak(Box::new(ClassDb::load_files(&files)?)));
        }
        Ok(applied)
    };

    let runner = || loop {
        let i = {
            let mut s = sched.lock().unwrap();
            loop {
                let i = s.next;
                if i >= jobs.len() {
                    return;
                }
                if !s.alone_running && (!alone[i] || s.running.is_empty()) {
                    s.next += 1;
                    s.running.insert(i);
                    s.alone_running = alone[i];
                    break i;
                }
                s = changed.wait(s).unwrap();
            }
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(i))).unwrap_or_else(|p| {
            let what = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            Err(format!("internal error: {what}").into())
        });
        {
            // One job's events together.
            let _out = std::io::stdout().lock();
            match result {
                Ok(a) => {
                    for text in &a.warnings {
                        emit(serde_json::json!({"event": "warning", "job": i, "text": text}));
                    }
                    for text in &a.drift {
                        emit(serde_json::json!({"event": "drift", "job": i, "text": text}));
                    }
                    for text in &a.conflicts {
                        emit(serde_json::json!({"event": "warning", "job": i, "text": format!("{text}: the later mod's version won")}));
                    }
                    for text in &a.merged {
                        emit(serde_json::json!({"event": "merged", "job": i, "text": text}));
                    }
                    emit(serde_json::json!({"event": "done", "job": i, "added": a.added, "replaced": a.replaced, "deleted": a.deleted}));
                }
                Err(e) => emit(serde_json::json!({"event": "error", "job": i, "message": e.to_string()})),
            }
        }
        let mut s = sched.lock().unwrap();
        s.running.remove(&i);
        s.finished[i] = true;
        s.alone_running = false;
        s.stages.remove(&i);
        s.done += sizes[i];
        prefetch.finished_before(s.finished.iter().position(|f| !f).unwrap_or(jobs.len()));
        changed.notify_all();
    };

    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) {
            scope.spawn(|| prefetch.work());
        }
        let runners: Vec<_> = (0..parallel.min(jobs.len()).max(1)).map(|_| scope.spawn(runner)).collect();
        for r in runners {
            let _ = r.join();
        }
        prefetch.stop();
    });
    progress(jobs.len(), 0.0, "done");
    Ok(())
}

/// `upk mod upgrade <mod> --game <dir> -o <out-dir> [--fast]`: the server's
/// `mod.upgrade` (serve.rs) over the game at `--game` (its folder or its
/// CookedPCConsole), progress on stderr, the report as JSON on stdout.
fn cmd_mod_upgrade(args: &[String]) -> Res {
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let input = args.iter().enumerate().find(|(i, a)| !a.starts_with('-') && (*i == 0 || !["--game", "-o"].contains(&args[i - 1].as_str()))).map(|(_, a)| a.clone()).ok_or("missing the mod to upgrade")?;
    let game = PathBuf::from(get("--game").ok_or("missing --game <game folder>")?);
    let out = get("-o").ok_or("missing -o <out-dir>")?;
    let cooked = if game.join("ChaosGame").join("CookedPCConsole").is_dir() { game.join("ChaosGame").join("CookedPCConsole") } else { game.clone() };
    if !cooked.join("Core.upk").exists() {
        return Err(format!("{} is not a game folder (no ChaosGame/CookedPCConsole/Core.upk)", game.display()).into());
    }
    let mut server = tempest_assets::serve::Server::with_events(|e| {
        if e["event"] == "upgrade.progress" {
            eprintln!("[upgrade] {} {}/{}", e["stage"].as_str().unwrap_or(""), e["done"], e["total"]);
        }
    });
    server.call("workspace.open", &serde_json::json!({ "dir": cooked.to_string_lossy() })).map_err(|e| e.to_string())?;
    let compression = if args.iter().any(|a| a == "--fast") { "fast" } else { "small" };
    let r = server.call("mod.upgrade", &serde_json::json!({ "mod": input, "out": out, "compression": compression })).map_err(|e| e.to_string())?;
    println!("{r}");
    Ok(())
}

fn cmd_mod_dir(args: &[String]) -> Res {
    let dir = PathBuf::from(&args[0]);
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|p| args.get(p + 1)).cloned();
    let id = get("--id").ok_or("missing --id")?;
    let name = get("--name").unwrap_or_else(|| id.clone());
    let version = get("--version").unwrap_or_else(|| "1.0.0".into());
    let author = get("--author");
    let files: Vec<&String> = args[1..].iter().filter(|a| a.to_ascii_lowercase().ends_with(".upk") || a.to_ascii_lowercase().ends_with(".tfc")).collect();
    if files.is_empty() {
        return Err("no package files given".into());
    }
    std::fs::create_dir_all(dir.join("files"))?;
    let esc = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut manifest = format!("[mod]\nid = {}\nname = {}\nversion = {}\n", esc(&id), esc(&name), esc(&version));
    if let Some(a) = author {
        manifest.push_str(&format!("\n[[mod.authors]]\nname = {}\n", esc(&a)));
    }
    std::fs::write(dir.join("manifest.toml"), manifest)?;
    for f in files {
        let p = Path::new(f);
        let fname = p.file_name().ok_or("bad file name")?;
        std::fs::copy(p, dir.join("files").join(fname))?;
        eprintln!("added files/{}", fname.to_string_lossy());
    }
    eprintln!("mod folder ready: {}\n  package + sign it with: just mod-pack {} <out.tempest>", dir.display(), dir.display());
    Ok(())
}

/// `upk wwise names <dir>`: the game parameters, switch groups and states the
/// banks of every `.pck` under `dir` decide with, each with its name when
/// known, how often it is used, and an example event.
fn wwise_names(dir: &str) -> Res {
    use std::collections::BTreeMap;
    use tempest_assets::wwise::{akpk, bnk, names};
    let mut files = Vec::new();
    let mut todo = vec![PathBuf::from(dir)];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pck")) {
                files.push(p);
            }
        }
    }
    files.sort();
    // id → (what, uses, an example bank).
    let mut seen: BTreeMap<u32, (&'static str, usize, String)> = BTreeMap::new();
    let mut note = |id: u32, what: &'static str, file: &Path| {
        let e = seen.entry(id).or_insert_with(|| {
            (
                what,
                0,
                file.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string(),
            )
        });
        e.1 += 1;
    };
    for f in &files {
        let Ok(pck) = akpk::Package::parse(&std::fs::read(f)?) else {
            continue;
        };
        for e in &pck.banks {
            let Ok(b) = bnk::Bank::parse(&e.data) else {
                continue;
            };
            let objects = b.objects();
            for ev in objects.iter().filter(|o| o.kind == bnk::EVENT) {
                for p in bnk::event_sounds(&objects, ev.id) {
                    for c in &p.when {
                        match c {
                            bnk::Condition::Crossfade { param, .. } => {
                                note(*param, "game parameter", f)
                            }
                            bnk::Condition::Switch {
                                group,
                                states,
                                state,
                            } => {
                                note(
                                    *group,
                                    if *state {
                                        "state group"
                                    } else {
                                        "switch group"
                                    },
                                    f,
                                );
                                for s in states {
                                    note(*s, "state", f);
                                }
                            }
                            bnk::Condition::Variant { .. } => {}
                        }
                    }
                }
            }
        }
    }
    for (id, (what, uses, bank)) in seen {
        println!(
            "{id:>10}  {what:<14}  {:<32}  {uses:>6} uses  e.g. {bank}",
            names::name(id).unwrap_or("?")
        );
    }
    Ok(())
}

/// `upk wwise …`: Wwise packages, banks and media.
fn cmd_wwise(args: &[String]) -> Res {
    use tempest_assets::audio;
    use tempest_assets::wwise::{akpk, bnk, fnv, names, vorbis};
    let sub = args[0].as_str();
    if sub == "names" {
        return wwise_names(args.get(1).ok_or("missing folder")?);
    }
    let quality = args.iter().position(|a| a == "--quality").and_then(|p| args.get(p + 1)).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.4);
    if sub == "convert" {
        let input = args.get(1).ok_or("missing input")?;
        let out = args.get(2).ok_or("missing output")?;
        let bytes = std::fs::read(input)?;
        let lower = out.to_ascii_lowercase();
        let result = if lower.ends_with(".wem") {
            let ogg = if bytes.starts_with(b"OggS") { bytes } else { audio::encode_ogg(&audio::decode_any(&bytes)?, quality)? };
            vorbis::ogg_to_wem(&ogg)?
        } else if lower.ends_with(".ogg") {
            if bytes.starts_with(b"RIFF") && bytes.len() > 22 && u16::from_le_bytes([bytes[20], bytes[21]]) == 0xFFFF {
                vorbis::wem_to_ogg(&bytes)?.0
            } else {
                audio::encode_ogg(&audio::decode_any(&bytes)?, quality)?
            }
        } else {
            audio::encode_wav(&audio::decode_any(&bytes)?)
        };
        std::fs::write(out, &result)?;
        eprintln!("wrote {} bytes to {out}", result.len());
        return Ok(());
    }
    let path = args.get(1).ok_or("missing package")?;
    let pck = akpk::Package::parse(&std::fs::read(path)?)?;
    let banks: Vec<(u64, bnk::Bank)> = pck.banks.iter().filter_map(|e| bnk::Bank::parse(&e.data).ok().map(|b| (e.id, b))).collect();
    // Every media file reachable: `(id, bytes, where)`.
    let media = |id: u32| -> Option<(Vec<u8>, String)> {
        for (bid, b) in &banks {
            if let Some((_, d)) = b.media().into_iter().find(|(i, _)| *i == id) {
                return Some((d.to_vec(), format!("bank {bid:08x}")));
            }
        }
        pck.streams.iter().find(|s| s.id == id as u64).map(|s| (s.data.clone(), "stream".to_string()))
    };
    let parse_id = |s: &str| -> u32 { s.parse::<u32>().or_else(|_| u32::from_str_radix(s.trim_start_matches("0x"), 16)).unwrap_or_else(|_| fnv::name_id(s)) };
    match sub {
        "ls" => {
            println!("{}: version {}, languages {:?}, {} banks, {} streams, {} externals", path, pck.version, pck.languages, pck.banks.len(), pck.streams.len(), pck.externals.len());
            for (bid, b) in &banks {
                let objects = b.objects();
                println!("bank {bid:08x}: version {}, {} embedded media, {} objects", b.version, b.media().len(), objects.len());
                for (id, d) in b.media() {
                    match vorbis::info(d) {
                        Ok(i) => println!("  media {id:>10}  {:>8} B  {} {} Hz {} ch {:.2}s", d.len(), i.codec, i.sample_rate, i.channels, i.duration()),
                        Err(e) => println!("  media {id:>10}  {:>8} B  {e}", d.len()),
                    }
                }
                for o in objects.iter().filter(|o| o.kind == bnk::EVENT) {
                    let (sources, _) = bnk::event_media(&objects, o.id);
                    let ids: Vec<String> = sources.iter().map(|s| format!("{}{}", s.id, if s.stream_type == 2 { " (stream)" } else { "" })).collect();
                    println!("  event {:>10}: {} action(s) -> media [{}]", o.id, bnk::event_actions(o).len(), ids.join(", "));
                }
            }
            for s in &pck.streams {
                match vorbis::info(&s.data) {
                    Ok(i) => println!("stream {:>10}  {:>8} B  {} {} Hz {} ch {:.2}s  lang {}", s.id, s.data.len(), i.codec, i.sample_rate, i.channels, i.duration(), pck.language_name(s.language)),
                    Err(e) => println!("stream {:>10}  {:>8} B  {e}", s.id, s.data.len()),
                }
            }
        }
        "event" => {
            let what = args.get(2).ok_or("missing event id or name")?;
            let id = parse_id(what);
            for (bid, b) in &banks {
                let objects = b.objects();
                if !objects.iter().any(|o| o.id == id && o.kind == bnk::EVENT) {
                    continue;
                }
                let (_, trail) = bnk::event_media(&objects, id);
                println!("event {id} ({what}) in bank {bid:08x}:");
                for (k, oid) in trail {
                    println!("  {} {oid}", bnk::kind_name(k));
                }
                for p in bnk::event_sounds(&objects, id) {
                    let s = &p.source;
                    let when: Vec<String> = p.when.iter().map(names::describe).collect();
                    println!("  media {} plugin {:#x} {} ({} bytes in memory){}", s.id, s.plugin, match s.stream_type { 0 => "in bank", 1 => "prefetch", _ => "streamed" }, s.in_memory_size, if when.is_empty() { String::new() } else { format!(": {}", when.join(", ")) });
                }
                return Ok(());
            }
            return Err(format!("no event {id} ({what}) in {path}").into());
        }
        "export" => {
            let what = args.get(2).ok_or("missing media id or event name")?;
            let out = args.get(3).ok_or("missing output file")?;
            let id = parse_id(what);
            let mut targets: Vec<u32> = Vec::new();
            if media(id).is_some() {
                targets.push(id);
            } else {
                for (_, b) in &banks {
                    let objects = b.objects();
                    if objects.iter().any(|o| o.id == id && o.kind == bnk::EVENT) {
                        targets.extend(bnk::event_media(&objects, id).0.into_iter().map(|s| s.id));
                    }
                }
            }
            if targets.is_empty() {
                return Err(format!("no media or event {id} ({what}) in {path}").into());
            }
            for (k, t) in targets.iter().enumerate() {
                let (bytes, place) = media(*t).ok_or_else(|| format!("media {t} is not in this package"))?;
                let name = if targets.len() == 1 { out.clone() } else { format!("{}.{t}.{}", out.rsplit_once('.').map(|x| x.0).unwrap_or(out), out.rsplit('.').next().unwrap_or("ogg")) };
                let lower = name.to_ascii_lowercase();
                let data = if lower.ends_with(".wem") {
                    bytes
                } else if lower.ends_with(".wav") {
                    audio::encode_wav(&audio::decode_any(&bytes)?)
                } else {
                    vorbis::wem_to_ogg(&bytes)?.0
                };
                std::fs::write(&name, &data)?;
                eprintln!("[{}/{}] media {t} ({place}) -> {name} ({} bytes)", k + 1, targets.len(), data.len());
            }
        }
        "import" => {
            let what = args.get(2).ok_or("missing media id")?;
            let input = args.get(3).ok_or("missing input file")?;
            let out = out_arg(args)?;
            let id = parse_id(what);
            let bytes = std::fs::read(input)?;
            let wem = if bytes.starts_with(b"RIFF") && bytes.len() > 22 && u16::from_le_bytes([bytes[20], bytes[21]]) == 0xFFFF {
                bytes
            } else {
                let ogg = if bytes.starts_with(b"OggS") { bytes } else { audio::encode_ogg(&audio::decode_any(&bytes)?, quality)? };
                vorbis::ogg_to_wem(&ogg)?
            };
            let mut pck = pck;
            let mut done = false;
            for e in pck.banks.iter_mut() {
                let mut b = bnk::Bank::parse(&e.data)?;
                if b.media().iter().any(|(i, _)| *i == id) {
                    b.replace_media(id, &wem)?;
                    e.data = b.to_bytes();
                    done = true;
                }
            }
            for s in pck.streams.iter_mut() {
                if s.id == id as u64 {
                    s.data = wem.clone();
                    done = true;
                }
            }
            if !done {
                return Err(format!("media {id} is not in {path}").into());
            }
            std::fs::write(&out, pck.to_bytes())?;
            eprintln!("replaced media {id} ({} bytes) -> {out}", wem.len());
        }
        "rewrite" => {
            let out = args.get(2).ok_or("missing output file")?;
            let bytes = pck.to_bytes();
            std::fs::write(out, &bytes)?;
            let same = std::fs::read(path)? == bytes;
            eprintln!("wrote {} bytes to {out}{}", bytes.len(), if same { " (identical)" } else { " (differs from the original)" });
        }
        _ => return Err(format!("unknown wwise subcommand {sub}").into()),
    }
    Ok(())
}

fn cmd_mcts(args: &[String]) -> Res {
    use serde_json::json;
    use tempest_assets::mcts::{self, doc::Doc, Kind, Tokens, Value};
    let sub = args[0].as_str();
    let tokens_for = |file: &Path| -> Tokens {
        if let Some(p) = args.iter().position(|a| a == "--tokens").and_then(|p| args.get(p + 1)) {
            if let Ok(bytes) = std::fs::read(p) {
                if let Some(mut t) = Tokens::from_binary(&bytes) {
                    t.source = p.clone();
                    return t;
                }
            }
            eprintln!("warning: no token tables in {p}, using the built-in ones");
        }
        let dir = file.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
        Tokens::for_dir(&dir)
    };
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|p| args.get(p + 1)).cloned();
    match sub {
        "tokens" => {
            let dir = args.get(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            let t = tokens_for(&dir.join("x.dat"));
            println!("{} fields, {} functions from {}", t.field_count(), t.function_count(), t.source);
            Ok(())
        }
        "ls" => {
            let path = Path::new(args.get(1).ok_or("missing file")?);
            let t = tokens_for(path);
            let doc = Doc::open(path, &t)?;
            println!("function {} ({:#x}), flags {}, tokens: {}", t.marshal_function_name(&doc.marshal).unwrap_or("?"), doc.marshal.function, doc.marshal.flags, t.source);
            let (tables, header) = doc.tables();
            for h in header {
                let v = doc.marshal.root.get(h).unwrap();
                println!("  {:<34} {}", t.name(h), mcts::doc::cell_text(&t, h, v));
            }
            for tb in tables {
                let info = doc.table_info(&[], tb)?;
                let cols: Vec<String> = info.columns.iter().map(|(c, n)| if *n == info.rows { t.name(*c) } else { format!("{}({n})", t.name(*c)) }).collect();
                println!("  {:<34} {:>7} rows  {}", t.name(tb), info.rows, cols.join(" "));
            }
            Ok(())
        }
        "dump" => {
            let path = Path::new(args.get(1).ok_or("missing file")?);
            let table = args.get(2).ok_or("missing table")?;
            let t = tokens_for(path);
            let doc = Doc::open(path, &t)?;
            let tb = t.token(table).ok_or("unknown table")?;
            let limit: usize = opt("--limit").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
            let find = opt("--find").map(|f| {
                let (k, v) = f.split_once('=').unwrap_or((&f, ""));
                (k.to_string(), v.to_string())
            });
            let rows = doc.row_at(&[])?.rows(tb).ok_or("not a table")?;
            let mut n = 0;
            for (i, r) in rows.iter().enumerate() {
                if let Some((k, v)) = &find {
                    let kt = t.token(k).ok_or("unknown field")?;
                    match r.get(kt) {
                        Some(val) if mcts::doc::cell_text(&t, kt, val) == *v => {}
                        _ => continue,
                    }
                }
                println!("{i}\t{}", mcts::row_json(&t, r));
                n += 1;
                if n >= limit {
                    break;
                }
            }
            Ok(())
        }
        "export" => {
            let path = Path::new(args.get(1).ok_or("missing file")?);
            let out = args.get(2).ok_or("missing output")?;
            let t = tokens_for(path);
            let doc = Doc::open(path, &t)?;
            let j = json!({ "function": t.marshal_function_name(&doc.marshal).map(|s| s.to_string()).unwrap_or_else(|| format!("{:#x}", doc.marshal.function)), "flags": doc.marshal.flags, "legacy": doc.marshal.legacy, "encoding": doc.marshal.encoding, "root": mcts::row_json(&t, &doc.marshal.root) });
            std::fs::write(out, serde_json::to_vec_pretty(&j)?)?;
            eprintln!("wrote {out}");
            Ok(())
        }
        "import" => {
            let input = args.get(1).ok_or("missing input")?;
            let out = Path::new(args.get(2).ok_or("missing output")?);
            let t = tokens_for(out);
            let j: serde_json::Value = serde_json::from_slice(&std::fs::read(input)?)?;
            let legacy = j.get("legacy").and_then(|v| v.as_bool()).unwrap_or(false);
            let function = match j.get("function") {
                Some(serde_json::Value::String(s)) if s.starts_with("0x") => u32::from_str_radix(&s[2..], 16)?,
                Some(serde_json::Value::String(s)) if legacy => t.function_index(s).ok_or_else(|| format!("unknown function {s}"))?,
                Some(serde_json::Value::String(s)) => t.function(s),
                Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
                _ => 0,
            };
            let m = mcts::Marshal { flags: j.get("flags").and_then(|v| v.as_u64()).unwrap_or(0) as u8, function, legacy, encoding: j.get("encoding").and_then(|v| v.as_u64()).unwrap_or(4) as u8, root: mcts::row_from_json(&t, j.get("root").ok_or("no root")?)? };
            std::fs::write(out, mcts::write_obscured(&m, &t))?;
            eprintln!("wrote {}", out.display());
            Ok(())
        }
        "set" => {
            let path = Path::new(args.get(1).ok_or("missing file")?);
            let table = args.get(2).ok_or("missing table")?;
            let out = opt("-o").ok_or("missing -o <out.dat>")?;
            let t = tokens_for(path);
            let mut doc = Doc::open(path, &t)?;
            let tb = t.token(table).ok_or("unknown table")?;
            let mut pairs = args[3..].iter().take_while(|a| !a.starts_with('-')).filter_map(|a| a.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())));
            let (key, id) = pairs.next().ok_or("missing <key>=<id>")?;
            let kt = t.token(&key).ok_or("unknown key field")?;
            let id = mcts::num_parse(t.kind(kt), &id)?;
            let found = doc.find(&[], tb, kt, id)?;
            let index = *found.first().ok_or("no row with that key")?;
            for (field, value) in pairs {
                let ft = t.token(&field).ok_or("unknown field")?;
                doc.set_text(&t, &[(tb, index)], ft, &value)?;
                eprintln!("{}[{index}].{} = {value}", table, field);
            }
            doc.save(&t, Some(Path::new(&out)))?;
            eprintln!("wrote {out}");
            Ok(())
        }
        "verify" => {
            let mut files: Vec<PathBuf> = Vec::new();
            for a in args[1..].iter().filter(|a| !a.starts_with('-')) {
                let p = PathBuf::from(a);
                if p.is_dir() {
                    collect_dats(&p, &mut files);
                } else {
                    files.push(p);
                }
            }
            let mut failed = 0;
            for f in &files {
                let t = tokens_for(f);
                let bytes = std::fs::read(f)?;
                let t0 = std::time::Instant::now();
                match mcts::parse_obscured(&bytes, &t) {
                    Ok(m) => {
                        let back = mcts::write_obscured(&m, &t);
                        let same = back == bytes;
                        let (tables, _) = { let d = &m.root; (d.entries.iter().filter(|(_, v)| matches!(v, Value::Rows(_))).count(), 0) };
                        let strings = m.root.entries.iter().filter(|(k, _)| t.kind(*k) == Kind::String).count();
                        let _ = strings;
                        println!("{} {}: {} bytes, {tables} tables, function {} ({:.2}s)", if same { "ok  " } else { "DIFF" }, f.display(), bytes.len(), t.marshal_function_name(&m).unwrap_or("?"), t0.elapsed().as_secs_f32());
                        if !same {
                            failed += 1;
                            if let Some(i) = back.iter().zip(bytes.iter()).position(|(a, b)| a != b) {
                                println!("     first difference at {i:#x} (rewrote {} bytes)", back.len());
                            }
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        println!("FAIL {}: {e}", f.display());
                    }
                }
            }
            println!("{} files, {failed} failed", files.len());
            if failed > 0 {
                return Err("verification failed".into());
            }
            Ok(())
        }
        _ => Err(format!("unknown mcts command {sub}").into()),
    }
}

/// Every `assembly.dat`, `Lang_*.dat` and `WordFilter.dat` under a folder.
fn collect_dats(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            collect_dats(&p, out);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            if lower == "assembly.dat" || lower == "wordfilter.dat" || (lower.starts_with("lang_") && lower.ends_with(".dat")) {
                out.push(p);
            }
        }
    }
}

fn cmd_swf(args: &[String]) -> Res {
    use tempest_assets::media;
    use tempest_assets::object::Parsed;
    use tempest_assets::swf::{info, Movie};
    let path = args.get(1).ok_or("missing package")?;
    let dir = script_dir(args, path);
    let db = load_db(&dir)?;
    let pf = PackageFile::open(path)?;
    let pkg = pf.load()?;
    let layout = package_layout(&pkg);
    let movies: Vec<usize> = (0..pkg.exports.len()).filter(|&i| pkg.class_name_of(PackageIndex::export(i)).eq_ignore_ascii_case("SwfMovie")).collect();
    if args[0] == "verify" {
        let mut failed = 0;
        for i in &movies {
            let Parsed::Object(o) = parse_export(&db, &pkg, layout, *i, &pkg.export_data[*i]) else { continue };
            let bytes = match media::swf_export(&pkg, &o) {
                Ok(b) => b,
                Err(_) => continue,
            };
            match Movie::parse(&bytes) {
                Ok(m) => {
                    let back = m.write();
                    if back != bytes {
                        failed += 1;
                        println!("DIFF {} ({} vs {} bytes)", pkg.object_path(PackageIndex::export(*i)), back.len(), bytes.len());
                    }
                }
                Err(e) => {
                    failed += 1;
                    println!("FAIL {}: {e}", pkg.object_path(PackageIndex::export(*i)));
                }
            }
        }
        println!("{} movies, {failed} failed", movies.len());
        return if failed == 0 { Ok(()) } else { Err("verification failed".into()) };
    }
    if args[0] == "dump" {
        let out = PathBuf::from(args.get(2).ok_or("missing directory")?);
        std::fs::create_dir_all(&out)?;
        for i in &movies {
            let Parsed::Object(o) = parse_export(&db, &pkg, layout, *i, &pkg.export_data[*i]) else { continue };
            let Ok(bytes) = media::swf_export(&pkg, &o) else { continue };
            std::fs::write(out.join(format!("{}.gfx", pkg.object_path(PackageIndex::export(*i)))), &bytes)?;
        }
        println!("{} movies", movies.len());
        return Ok(());
    }
    let what = args.get(2).ok_or("missing export")?;
    let i = what.parse::<usize>().ok().or_else(|| movies.iter().copied().find(|&i| pkg.object_path(PackageIndex::export(i)).eq_ignore_ascii_case(what))).ok_or("no such movie")?;
    let Parsed::Object(o) = parse_export(&db, &pkg, layout, i, &pkg.export_data[i]) else { return Err("not an object".into()) };
    let m = Movie::parse(&media::swf_export(&pkg, &o)?)?;
    println!("{}", serde_json::to_string_pretty(&info(&m))?);
    Ok(())
}

/// `upk live baseline|changes` for the hot reload mod. The result (or
/// `{"error"}`) goes to the result file when one is given: the mod starts
/// this without a console and only reads that file.
fn cmd_live(args: &[String]) -> Res {
    use tempest_assets::live;
    let (result, out) = match args[0].as_str() {
        "baseline" if args.len() >= 3 => (live::baseline(Path::new(&args[1]), Path::new(&args[2])), args.get(3)),
        "changes" => {
            let req = std::fs::read(&args[1]).map_err(|e| format!("{}: {e}", args[1])).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()));
            (req.map_err(Into::into).and_then(|r| live::changes(&r)), args.get(2))
        }
        _ => return Err("usage: upk live baseline <cooked-dir> <state-dir> [<result.json>] | changes <request.json> [<result.json>]".into()),
    };
    let (value, failed) = match result {
        Ok(v) => (v, None),
        Err(e) => (serde_json::json!({ "error": e.to_string() }), Some(e.to_string())),
    };
    let text = serde_json::to_string(&value)?;
    match out {
        Some(path) => std::fs::write(path, text)?,
        None => println!("{text}"),
    }
    match failed {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}

/// `upk as2 list|pcode|source|verify` over extracted movies.
fn cmd_as2(args: &[String]) -> Res {
    use tempest_assets::swf::{as2, Movie};
    let load = |p: &str| -> Result<Movie, Box<dyn std::error::Error>> { Ok(Movie::parse(&std::fs::read(p)?)?) };
    match args[0].as_str() {
        "list" => {
            let m = load(&args[1])?;
            for s in as2::scripts(&m) {
                println!("{:<14} {:<12} {:>7} bytes  {}", s.loc.key(), s.kind, s.bytes.len(), s.label);
            }
            Ok(())
        }
        "pcode" | "source" => {
            let m = load(&args[1])?;
            for s in as2::scripts(&m) {
                if args.get(2).is_some_and(|k| *k != s.loc.key()) {
                    continue;
                }
                println!("// ---- {} {} {}", s.loc.key(), s.kind, s.label);
                let script = as2::action::Script::decode(&s.bytes)?;
                if args[0] == "pcode" {
                    print!("{}", as2::pcode::print(&script));
                } else {
                    print!("{}", as2::decompile::source(&script));
                }
            }
            Ok(())
        }
        "recompile" => {
            let mut m = load(&args[1])?;
            let out = args.get(2).ok_or("missing output file")?;
            let mut n = 0;
            for s in as2::scripts(&m.clone()) {
                let script = as2::action::Script::decode(&s.bytes)?;
                let compiled = as2::compile::compile(&as2::decompile::source(&script))?;
                as2::replace(&mut m, &s.loc, &compiled.encode()?)?;
                n += 1;
            }
            std::fs::write(out, m.write())?;
            println!("{n} scripts recompiled");
            Ok(())
        }
        "verify" => {
            let mut files = Vec::new();
            for a in &args[1..] {
                let p = Path::new(a);
                if p.is_dir() {
                    let mut v: Vec<PathBuf> = std::fs::read_dir(p)?.filter_map(|e| e.ok().map(|e| e.path())).collect();
                    v.sort();
                    files.extend(v);
                } else {
                    files.push(p.to_path_buf());
                }
            }
            let stats = as2::verify::Stats::default();
            let mut stats = stats;
            for f in &files {
                let Ok(m) = Movie::parse(&std::fs::read(f)?) else { continue };
                for s in as2::scripts(&m) {
                    let what = format!("{} {}", f.file_name().unwrap_or_default().to_string_lossy(), s.loc.key());
                    for problem in stats.check(&s.bytes) {
                        println!("{what}: {problem}");
                    }
                }
            }
            println!("{stats}");
            Ok(())
        }
        _ => Err(format!("unknown as2 subcommand {}", args[0]).into()),
    }
}

/// `upk light info|export|stats|bake` (`lightbake/`).
fn cmd_light(args: &[String]) -> Res {
    use std::collections::HashMap;
    use std::sync::Arc;
    use tempest_assets::edit::Editor;
    use tempest_assets::level::LightMap;
    use tempest_assets::lightbake::{self, scene, write};
    use tempest_assets::object::Native;
    use tempest_assets::texcache::TextureSource;
    let sub = args[0].as_str();
    let path = args[1].as_str();
    let dir = script_dir(args, path);
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let all = |name: &str| -> Vec<String> { args.iter().enumerate().filter(|(_, a)| *a == name).filter_map(|(i, _)| args.get(i + 1).cloned()).collect() };
    let db = load_db(&dir)?;
    let src = TextureSource::open(&dir)?;
    match sub {
        "info" => {
            let mut ed = Editor::open(&db, path)?;
            let i = ed.find(args.get(2).ok_or("missing component")?)?;
            println!("{}", serde_json::to_string_pretty(&lightbake::info_json(&mut ed, i)?)?);
            match lightbake::decode(&mut ed, &src, i, 0) {
                Ok(m) => {
                    let mean = m.texels.iter().map(|t| t.irradiance()).fold([0f32; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
                    let n = m.texels.len().max(1) as f32;
                    println!("decoded {}x{} at {:?} of a {:?} atlas; mean irradiance {:.4} {:.4} {:.4}", m.width, m.height, m.origin, m.atlas, mean[0] / n, mean[1] / n, mean[2] / n);
                }
                Err(e) => println!("not decoded: {e}"),
            }
            Ok(())
        }
        "export" => {
            let mut ed = Editor::open(&db, path)?;
            let i = ed.find(args.get(2).ok_or("missing component")?)?;
            let out = args.get(3).ok_or("missing output")?;
            let exposure: f32 = opt("--exposure").map(|s| s.parse()).transpose()?.unwrap_or(1.0);
            let m = lightbake::decode(&mut ed, &src, i, 0)?;
            std::fs::write(out, tempest_assets::dds::write_png(m.width as u32, m.height as u32, &lightbake::irradiance_rgba(&m, exposure))?)?;
            Ok(())
        }
        "stats" => {
            // Encoding evidence over every texture light map of the packages.
            let mut n = 0usize;
            let mut scale0 = [f32::INFINITY, f32::NEG_INFINITY];
            let mut scale1 = [f32::INFINITY, f32::NEG_INFINITY];
            let mut scale2 = [f32::INFINITY, f32::NEG_INFINITY];
            let mut below_one = 0usize;
            let mut simple_textures = 0usize;
            let mut whole_res = 0usize;
            let mut decoded = 0usize;
            let (mut bright, mut bright_max255) = (0usize, 0usize);
            let mut hist = [0usize; 8];
            let mut flags: HashMap<u32, usize> = HashMap::new();
            for p in args[1..].iter().filter(|a| a.ends_with(".upk")) {
                let mut ed = Editor::open(&db, p)?;
                for i in 0..ed.pkg.exports.len() {
                    let class = ed.pkg.class_name_of(PackageIndex::export(i));
                    if class.eq_ignore_ascii_case("LightMapTexture2D") {
                        if let Ok(f) = ed.with_object(i, |_, o| match &o.native {
                            Native::Texture2D(t) => t.lightmap_flags.unwrap_or(0),
                            _ => 0,
                        }) {
                            *flags.entry(f).or_default() += 1;
                        }
                        continue;
                    }
                    if !db.class_is_a(&class, "StaticMeshComponent") {
                        continue;
                    }
                    let Ok(LightMap::TwoD { textures, coordinate_scale, .. }) = lightbake::component_light_map(&mut ed, i, 0) else { continue };
                    n += 1;
                    let upd = |r: &mut [f32; 2], v: &[f32; 3]| {
                        for x in v {
                            r[0] = r[0].min(*x);
                            r[1] = r[1].max(*x);
                        }
                    };
                    upd(&mut scale0, &textures[0].1);
                    upd(&mut scale1, &textures[1].1);
                    upd(&mut scale2, &textures[2].1);
                    if textures[..2].iter().any(|t| t.1.iter().any(|x| *x < 1.0)) {
                        below_one += 1;
                    }
                    if !textures[2].0.is_null() {
                        simple_textures += 1;
                    }
                    let Ok(m) = lightbake::decode(&mut ed, &src, i, 0) else { continue };
                    decoded += 1;
                    let inner = (coordinate_scale[0] * m.atlas.0 as f32).round();
                    if (coordinate_scale[0] * m.atlas.0 as f32 - inner).abs() < 1e-3 && m.width as f32 == inner + 2.0 {
                        whole_res += 1;
                    }
                    for (nac, dmc) in &m.bytes {
                        let mx = *nac.iter().max().unwrap();
                        hist[(mx / 32) as usize] += 1;
                        // NormalizedAverageColor is divided by its largest
                        // channel: away from black it should be ~255.
                        if dmc.iter().map(|&b| b as u32).sum::<u32>() / 3 > 64 {
                            bright += 1;
                            if mx >= 247 {
                                bright_max255 += 1;
                            }
                        }
                    }
                }
            }
            println!("components with texture light maps: {n} (decoded {decoded})");
            println!("ScaleVectors: NormalizedAverageColor {scale0:?}, DirectionalMaxComponent {scale1:?}, simple {scale2:?}; components with a scale below 1: {below_one}");
            println!("simple light map textures present: {simple_textures}");
            println!("decoded components whose rectangle is CoordinateScale·atlas + 2 padding texels (whole texels): {whole_res}");
            println!("NormalizedAverageColor max channel histogram (/32): {hist:?}");
            println!("bright texels (DirectionalMaxComponent avg > 64): {bright}, of which NAC max channel >= 247: {bright_max255}");
            println!("LightmapFlags of LightMapTexture2D: {flags:?}");
            Ok(())
        }
        "bake" => {
            let outdir = opt("-o").ok_or("missing -o <outdir>")?;
            std::fs::create_dir_all(&outdir)?;
            let mut eds: Vec<Editor> = vec![Editor::open(&db, path)?];
            let mut files = vec![path.to_string()];
            // Levels next to the map; meshes and the class database from -I.
            let map_dir = Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
            let listing: Vec<PathBuf> = std::fs::read_dir(&map_dir)?.filter_map(|e| e.ok()).map(|e| e.path()).collect();
            for name in tempest_assets::map::streamed_levels(&mut eds[0]) {
                let want = format!("{name}.upk");
                match listing.iter().find(|p| p.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(&want)).unwrap_or(false)) {
                    Some(found) => {
                        eds.push(Editor::open(&db, found)?);
                        files.push(found.to_string_lossy().to_string());
                    }
                    None => eprintln!("note: streamed level {name} not found"),
                }
            }
            let t = std::time::Instant::now();
            let mut levels: Vec<scene::LevelData> = eds.iter_mut().enumerate().map(|(k, ed)| scene::gather(ed, &db, k, &files[k])).collect();
            let mut meshes: HashMap<scene::MeshKey, Arc<scene::MeshData>> = HashMap::new();
            let mut missing: Vec<String> = Vec::new();
            for l in &mut levels {
                meshes.extend(l.meshes.drain());
                missing.append(&mut l.missing);
            }
            missing.sort();
            missing.dedup();
            let mut unresolved = 0;
            for m in missing {
                let mut got = None;
                for ed in eds.iter_mut() {
                    if let Some(j) = (0..ed.pkg.exports.len()).find(|&j| ed.pkg.object_path(PackageIndex::export(j)).eq_ignore_ascii_case(&m)) {
                        got = scene::mesh_from(ed, &db, j);
                        break;
                    }
                }
                if got.is_none() {
                    let root = m.split('.').next().unwrap_or("");
                    let f = dir.join(format!("{root}.upk"));
                    if f.exists() {
                        let mut ed = Editor::open(&db, &f)?;
                        if let Ok(j) = ed.find(m.split_once('.').map(|x| x.1).unwrap_or(&m)) {
                            got = scene::mesh_from(&mut ed, &db, j);
                        }
                    }
                }
                match got {
                    Some(md) => {
                        meshes.insert(scene::MeshKey::Path(m), Arc::new(md));
                    }
                    None => unresolved += 1,
                }
            }
            let instances: usize = levels.iter().map(|l| l.instances.len()).sum();
            let lights: usize = levels.iter().map(|l| l.lights.len()).sum();
            eprintln!("gathered {} levels, {instances} mesh components, {lights} static lights, {} meshes ({unresolved} not found) in {:.1}s", levels.len(), meshes.len(), t.elapsed().as_secs_f32());
            let level_names: Vec<String> = files.iter().map(|f| Path::new(f).file_stem().unwrap().to_string_lossy().to_ascii_lowercase()).collect();
            let want_levels: Vec<usize> = all("--level").iter().filter_map(|n| level_names.iter().position(|l| l.eq_ignore_ascii_case(n))).collect();
            let mut want_comps: Vec<(usize, usize)> = Vec::new();
            for c in all("--component") {
                let (l, i) = c.split_once(':').ok_or("--component <level>:<idx|path>")?;
                let li = level_names.iter().position(|x| x.eq_ignore_ascii_case(l)).ok_or_else(|| format!("no level {l}"))?;
                want_comps.push((li, eds[li].find(i)?));
            }
            if want_levels.is_empty() && want_comps.is_empty() {
                return Err("say what to bake: --level <name> or --component <level>:<idx|path>".into());
            }
            let opts = lightbake::bake::Options {
                shadow_samples: opt("--shadow-samples").map(|s| s.parse()).transpose()?.unwrap_or(8),
                sky_samples: opt("--sky-samples").map(|s| s.parse()).transpose()?.unwrap_or(64),
                indirect_rays: opt("--indirect").map(|s| s.parse()).transpose()?.unwrap_or(0),
                albedo: opt("--albedo").map(|s| s.parse()).transpose()?.unwrap_or(0.08),
                environment_scale: opt("--environment-scale").map(|s| s.parse()).transpose()?.unwrap_or(1.0),
                // Path traced on the CPU, every surface at `--albedo` (material colours need the Studio's backend).
                path_traced: args.iter().any(|a| a == "--path-traced"),
                bounces: opt("--bounces").map(|s| s.parse()).transpose()?.unwrap_or(3),
                denoise_radius: opt("--denoise").map(|s| s.parse()).transpose()?.unwrap_or(2),
            };
            let select = |i: &scene::Instance| want_levels.contains(&i.level) || want_comps.contains(&(i.level, i.export));
            let t = std::time::Instant::now();
            let out = lightbake::run(&levels, &meshes, &select, &opts, lightbake::Extras::default(), &mut |d, n| {
                if d % 20 == 0 || d == n {
                    eprint!("\rbaking {d}/{n}");
                }
            });
            eprintln!("\nbaked {} components ({} triangles in the shadow BVH, {} lights) in {:.1}s; skipped {}", out.report.len(), out.triangles, out.lights, t.elapsed().as_secs_f32(), out.skipped.len());
            for s in out.skipped.iter().take(10) {
                eprintln!("  skipped {s}");
            }
            if args.iter().any(|a| a == "--compare") {
                let (mut agg, mut cnt) = ([0f64; 4], 0usize);
                let (mut same, mut lists) = (0usize, 0usize);
                for (li, allocs) in out.per_level.iter().enumerate() {
                    for a in allocs {
                        let shipped_guids = match lightbake::component_light_map(&mut eds[li], a.component, 0) {
                            Ok(LightMap::TwoD { light_guids, .. }) => light_guids,
                            _ => continue,
                        };
                        lists += 1;
                        let same_lights = shipped_guids.len() == a.light_guids.len() && shipped_guids.iter().all(|g| a.light_guids.contains(g));
                        same += same_lights as usize;
                        let Ok(m) = lightbake::decode(&mut eds[li], &src, a.component, 0) else { continue };
                        if let Some(c) = lightbake::compare(&m, &a.samples, a.size) {
                            if args.iter().any(|a| a == "-v") {
                                println!("{}:{} {} lights shipped {} ours {} same={same_lights} {c}", level_names[li], a.component, eds[li].pkg.object_name(PackageIndex::export(a.component)), shipped_guids.len(), a.light_guids.len());
                                let name_of = |g: &tempest_upk::io::Guid| -> String {
                                    levels.iter().flat_map(|l| l.lights.iter()).find(|l| l.lightmap_guid == *g || l.light_guid == *g).map(|l| format!("{}{}:{:?}", l.name, if l.lightmap_guid == *g { "" } else { "(LightGuid)" }, l.kind)).unwrap_or_else(|| lightbake::guid_text(g))
                                };
                                println!("  shipped: {:?}", shipped_guids.iter().map(name_of).collect::<Vec<_>>());
                                println!("  ours:    {:?}", a.light_guids.iter().map(name_of).collect::<Vec<_>>());
                            }
                            agg[0] += c["meanBaked"].as_f64().unwrap_or(0.0);
                            agg[1] += c["meanShipped"].as_f64().unwrap_or(0.0);
                            agg[2] += c["meanAbsDiff"].as_f64().unwrap_or(0.0);
                            agg[3] += c["medianRatio"].as_f64().unwrap_or(0.0);
                            cnt += 1;
                        }
                    }
                }
                println!("light lists identical to the shipped ones: {same}/{lists}");
                if cnt > 0 {
                    let k = cnt as f64;
                    println!("compared {cnt}: mean irradiance baked {:.4} shipped {:.4}, mean |diff| {:.4}, mean of median ratios baked/shipped {:.3}", agg[0] / k, agg[1] / k, agg[2] / k, agg[3] / k);
                }
            }
            if args.iter().any(|a| a == "--no-write") {
                return Ok(());
            }
            for li in 0..eds.len() {
                if out.per_level[li].is_empty() {
                    continue;
                }
                if write::template(&eds[li]).is_none() {
                    let from = (0..eds.len()).find(|&k| k != li && write::template(&eds[k]).is_some()).ok_or("no level has a light map texture")?;
                    let (a, b) = if li < from {
                        let (x, y) = eds.split_at_mut(from);
                        (&mut x[li], &mut y[0])
                    } else {
                        let (x, y) = eds.split_at_mut(li);
                        (&mut y[0], &mut x[from])
                    };
                    write::ensure_template(a, b)?;
                }
                let w = write::write(&mut eds[li], &db, &out.per_level[li], 1024)?;
                let dest = Path::new(&outdir).join(Path::new(&files[li]).file_name().unwrap());
                eds[li].save(&dest)?;
                println!("{}: {} components, atlases {:?}, {} textures, {} lower LOD light maps cleared -> {}", level_names[li], w.components, w.atlases, w.textures.len(), w.cleared_lods, dest.display());
            }
            Ok(())
        }
        _ => Err(format!("unknown light subcommand {sub}").into()),
    }
}
