# UnrealScript: backend

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

### Studio backend (`serve.rs`, `json.rs`)

Studio workspace files and the mod cooker in `serve.rs`: `twrk.save {out, mode, state, include}`
writes a `.twrk` zip (`twrk.rs`: `workspace.json` + `deltas/` + `files/` + `bases/`; linked mode
makes each package delta from the bytes Save would write, `Package::parse(&ed.bytes())`, since the
in-memory package can differ from its saved form), `twrk.read` returns the manifest, `twrk.apply`
applies it to the open workspace (deltas through `delta::apply`, whole packages through
`Editor::replace_package`, marshals replaced or delta-applied, portable-only external packages
unpacked under `<cache>/tempest-studio/twrk/`, carried bases put back with `basestore::restore`).

Project folders (`project.rs`: names, hashes, merges; `split.rs`: a `Delta` as one-object deltas and back;
`serve/project_calls.rs`: the calls). The files are `project.json` and `edits/{objects,tables,sounds,whole}/…`, one per
edited object, row or sound; `target_of(path)` says what a file is about, never its name's spelling. Each file is
compared three ways: *seen* (as last read or written, in memory), the disk, and *mine* (made from the open edits, cached
per package and table).
- `project.read {dir}` → `{details, local}`; `project.open {dir}` puts the edits into the open workspace;
  `project.status` → `{changed}`; `project.close`; `project.check` builds everything again from the files and compares.
- `project.save {dir, details, local, take?}` writes what changed here and loads what changed there. The answer has
  `packages`, `clean`, `docs` (what was loaded), `written`, `removed`, `conflicts` (`{kind, name, detail, file, path, mine,
  theirs, clashes: [{at, base, mine, theirs}]}`), `problems` (`{path, why, damaged}`, said by every save until solved),
  `warnings`, and `details` when somebody else changed them. `take` answers conflicts: `{path: "mine"|"theirs"}` or
  `{path: {"/row/FIELD": side}}`; the version not taken goes to `.studio/replaced/`.
- `project.merge {files: [{path, base, mine, theirs, out}], take}` does the same for git's three versions.
- `project.diff {files: [{path, was, now}], brief?, pictures?}` (`serve/project_diff.rs`, `readable.rs`): what differs between two
  versions of project files, in words: `{path, kind, name, detail, file, change, fields: [{at, was, now}], lines: [[kind,
  text]], more, pictures, note, open}`. No `was` or `now` of an edit means the game's own row or object. `brief` only names them.
- A conflict taken whole also has `sides: [{at, base, mine, theirs, both}]` and, for a texture, `pictures`.
- `project.convert {dir, details, local, from}` makes a folder of an open `.twrk` project, checks it, and only then
  renames `from` to `.bak`.

*alias*: the same edit in other bytes (another Studio or game version) is no change. *held*: a file whose edit could not be
applied is never written or deleted. Files of 256 KB and more are zstd-packed; hashes are of the content.
Prove the splitting on real packages with `upk delta split`.

Lists for the Studio's pages: `mcts.catalog` (cards, talents, abilities and cosmetics by name), `mcts.thing {kind, id}` (the texts
and numbers of one, each with the path to write it), `mcts.thumbs {items?, bots?, objects?, maxSize?}` (their pictures).

`mod.changes` lists every source of edited content per game file: dirty editors, dirty marshals,
files with a recorded base (`basestore::all`) and exported copies (`copies.rs`; `package.save` /
`mcts.save` with `out` write a copy with `Editor::save_copy`, keep the edits unsaved and register
it), each with its base (`recorded`, launcher `backup`, else `game`: the game folder's own file is
taken as the original); `mod.preview` and `mod.cook` take `{source, target, kind, mode}` items
(`mod_item`: content from memory when the source is open and dirty, else the file; a delta against
the recorded base, the launcher backup or the game folder's file; a target missing from the game
folder must be shipped whole); `mod.match` finds the game file a file from anywhere is a copy of; `mod.upgrade {mod, out,
compression}` rewrites a mod package with its game files as today's deltas ([deltas](deltas.md));
`mod.addCopy` / `mod.forgetCopy`; `delta.record {path, from}` records a base from another file.
`mod.cook` writes a launcher mod folder (manifest like the launcher cooker's `buildManifest`,
README.md, icon.png, `deltas/` (made with sharing on; a delta none of whose object files another
delta uses is made again without sharing, so it stays version 1; object files written once into
`shared/`; the result's `shared {files, uses, bytes, saved}`), `files/`, extra files; an extra
folder with an empty `dest` is copied into the mod root as laid out, skipping dotfiles,
`manifest.toml` and `.tempest`, which is how a Studio project's `mod-files/` ships). `object.list`
(`Editor::edit_list`, `ListOp`: add/duplicate/remove array elements, remove a property) and
`object.duplicate` (`Editor::duplicate`). `mcts.addRow` (`Workspace::append_row`: fresh id from the
table's named id column, `renumber` of nested sets, message copies, or a pasted JSON row) and
`mcts.usages`. `delta::apply` judges drift before running the deletes (a delete changes the
canonical hash of objects that referred to the deleted one).

`upk serve` is a JSON-lines RPC server over stdin/stdout for `Tempest.Studio`: one request per line
(`{"id", "method", "params"}`), one response per line (`{"id", "ok", "result" | "error", "ms"}`),
plus id-less event lines (`{"event": "search.progress", ...}`). It keeps the `ClassDb` (an `Arc` editors borrow as
`'static`; one a script save replaced stays in `old_dbs` until no open or kept editor uses it,
`retire_dbs` between requests), the `TextureSource`, one `Editor` per
opened package (keyed by canonical path) and a per-package search index in memory (built on a
background thread from `workspace.open`, ≈2 s for a full cooked folder, joined by `index_all` before
the first search, batch plan or textured mesh/material preview). Methods:
`workspace.{open,packages,search,summary,trim}`, `package.{open,tables,close,dirty,save,rewrite,verify}`,
`object.{get,text,set,rename,delete,copy,deps,extract}`,
`texture.{info,preview,export,exportAll,import}`, `mesh.{info,preview,export}`,
`material.{preview,gameShader,setParameter,setTexture,newInstance}` (game shaders: assets.md),
`media.{preview,export,import}`, `mod.dir`. `script.{source,compile,export}` drive
`tempest_unrealscript::toolchain`: `source` decompiles the package once (cached) and returns the
class owning the export; `compile` writes the cached sources with one class replaced to a temp dir,
compiles them conformed to the file on disk (`CompileOptions::for_replacement`, dependencies from
`build_order` of the workspace) and swaps the result into the open `Editor` (`replace_package`,
dirty until saved); errors come back as `compile failed: {"class","line","detail","message"}`; with
`create: true` the class may be new (a valid identifier the package does not have): it is compiled
in with the others and `added` gives its export. `json.rs` renders tables, parsed objects and
property values (`{"t": kind, "v": ...}`; references as `{ref, path, class}`); previews travel as
base64. Saving in place drops and reopens the editor, because the original is memory-mapped. The
TypeScript mirror of the shapes is `Tempest.Studio/electron/src/ipc/contract.ts` (`UpkMethods`):
keep both in sync.

### Serve performance notes
Background work from `workspace.open` on: the search index plus its object-path owners map
(`owners`, `index_lookup` without scanning every export), `assembly.dat` + languages (`mcts_job`),
and a decompile of each script package opened (`script_jobs`, used when the file is unchanged).
`Package::read_summary` reads 64 KiB (4 MiB only on failure); chunks are (de)compressed in parallel
(`par_map`); cross-package lookups for previews share loaded packages between requests
(`material_ops::load_shared`, 768 MiB LRU, invalidated by size/mtime and `forget_shared` on save).
Unedited packages closed with `package.close` are kept for reopening within 256 MiB of file size
(about twice that in memory). `workspace.trim` drops both caches and the preview and movie caches
and returns the memory to the system (`release_memory`: `upk` and the native Studio run on
mimalloc, `mi_collect`): Match Ledger sends it once its reads go quiet, as a tool kept between
bursts otherwise grows by gigabytes. `workspace.open` and its background jobs (search index,
marshals) call `release_memory` when they finish, as does freeing a previous folder's state.
The class database is reused when the same folder is reopened with unchanged script packages.
Compiler/decompiler lookups are cached (`Context` import resolution reset on every package load,
per-struct child names and operator lists, model name index): keep caches keyed on state that only
grows, and recheck byte identity with `scripts/verify.sh` on 8.1 and 0.57. A panic in a request is
returned as that request's error instead of ending the server.

`ClassDb::load_files` parses the script packages in parallel (`Context::load_files_parallel`,
`par::map`; 0.75 s for 8.1's 16 packages) and `list_packages` reads the 993 summaries in parallel;
it frees the script packages' `ShaderCache` payloads (41 MB in 8.1, nothing reads them through it).
A package's search index (`pathindex.rs`) keeps its object paths as a tree of dot-separated parts:
each distinct part once, one `(parent, part)` node per distinct prefix (8.1: 200 MB of paths, 20 MB
of parts, 2.8 M nodes). A search is one `memmem` pass over the parts, then one pass marking the
nodes whose path holds the query (queries with dots match the parts around them); `owners` is two
sorted arrays (path hash, package) built from hashes extended part by part. The search index is
persisted compressed under the OS cache folder (`<cache>/tempest-studio/index/<hash>.idx`, `TSI2`,
entries reused while a package's size and mtime match; an older file is rebuilt once).
Marshal values are 24 bytes (`Box<str>`, `Box<[u8]>`, `Box<Vec<Row>>`) and strings are allocated to
their length: 8.1's `assembly.dat` and 14 languages take 289 MB parsed.
`upk serve` answers framed after `{"method":"protocol","params":{"frames":true}}`: header line `{id,
ok, ms, len, bin:[…]}` + result JSON + raw payloads (`BinSink`, `{"$bin": n}` markers); without the
handshake payloads are base64 as before (scripted sessions). `package.open`/`package.tables` return
the export table as columns (`json::tables_compact`).
