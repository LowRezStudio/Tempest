//! The tools of both MCP servers, and their documentation: the window's
//! server (`windowed.rs`) and the headless one (`headless.rs`) list the same
//! tools, so an agent meets one API. Every description is written to be
//! enough on its own — what a tool answers, the shapes of its arguments and
//! the workflows around it — so nothing sends an agent to this source.

use rmcp::model::{Implementation, JsonObject, ServerCapabilities, ServerConfig, Tool};
use serde_json::{json, Value as J};

/// The properties of `studio_swf` (the same as the Electron Studio's).
const SWF_PROPS: &str = r#"{ "action": { "type": "string", "enum": ["movies", "open", "status", "tree", "timeline", "info", "script", "setScript", "edit", "remove", "revert", "text", "layers", "apply", "discard", "addImage", "replaceImage", "exportImage", "character", "shapeStyle", "shapeSvg", "editText", "staticText", "addGlyphs", "export", "compile"] }, "path": { "type": "string" }, "index": { "type": "integer" }, "object": { "type": "string" }, "query": { "type": "string" }, "sprite": { "type": "integer" }, "frame": { "type": "integer" }, "node": { "type": "string", "enum": ["movie", "frames", "texts", "scripts", "images", "linkage", "tags"] }, "character": { "type": "integer" }, "depth": { "type": "integer" }, "kind": { "type": "string" }, "section": { "type": "string", "enum": ["texts", "scripts", "images", "linkage", "tags"] }, "tag": { "type": "integer" }, "key": { "type": "string" }, "source": { "type": "string" }, "pcode": { "type": "string" }, "text": { "type": "string" }, "limit": { "type": "integer" }, "offset": { "type": "integer" }, "x": { "type": "number" }, "y": { "type": "number" }, "dx": { "type": "number" }, "dy": { "type": "number" }, "scaleX": { "type": "number" }, "scaleY": { "type": "number" }, "rotation": { "type": "number" }, "skew": { "type": "number" }, "matrix": { "type": "object" }, "alpha": { "type": "number" }, "name": { "type": "string" }, "hide": { "type": "array", "items": { "type": "integer" } }, "show": { "type": "array", "items": { "type": "integer" } }, "solo": { "type": "array", "items": { "type": "integer" } }, "showAll": { "type": "boolean" }, "file": { "type": "string" }, "texture": { "type": "string" }, "shape": { "type": "boolean" }, "place": { "type": "boolean" }, "cxform": { "type": ["object", "null"] }, "styleKey": { "type": "string" }, "value": { "type": "string" }, "svg": { "type": "string" }, "fit": { "type": "boolean" }, "props": { "type": "object" }, "record": { "type": "integer" }, "color": { "type": "string" }, "chars": { "type": "string" }, "format": { "type": "string", "enum": ["svg", "png", "ttf", "sound", "binary"] }, "scale": { "type": "integer" } }"#;

/// The properties of `studio_map` (the same as the Electron Studio's, plus
/// `index`: the nav mesh actor of the `navmesh` action).
const MAP_PROPS: &str = r#"{
    "action": { "type": "string", "enum": [
        "list", "open", "levels", "actors", "select", "move", "show", "kismet", "link", "unlink",
        "palette", "addNode", "removeNode", "actorPalette", "addActor", "removeActor", "heavyWalls",
        "canBaseOn", "export", "matinee", "setKey", "addKey", "removeKey", "matineeTime",
        "setInterpMode", "setTangents", "keyAtPlayhead", "matinees", "newMatinee", "addGroup",
        "removeGroup", "setGroup", "addTrack", "removeTrack", "setProps", "connect", "navmesh",
        "undo", "collision", "brush", "setBrush", "bake", "lightInfo"
    ] },
    "path": { "type": "string" },
    "level": { "type": "string" },
    "export": { "type": "integer" },
    "category": { "type": "string" },
    "filter": { "type": "string" },
    "location": { "type": "array", "items": { "type": "number" } },
    "rotation": { "type": "array", "items": { "type": "number" } },
    "categories": { "type": "object" },
    "levels": { "type": "object" },
    "shading": { "type": "string", "enum": ["lit", "unlit", "untextured", "wireframe"] },
    "sequence": { "type": "integer" },
    "from": { "type": "integer" },
    "to": { "type": "integer" },
    "output": { "type": "integer" },
    "input": { "type": "integer" },
    "variable": { "type": "integer" },
    "nodeClass": { "type": "string" },
    "actorClass": { "type": "string" },
    "newClass": { "type": "string" },
    "mesh": { "type": "object" },
    "classes": { "type": "boolean" },
    "x": { "type": "number" },
    "y": { "type": "number" },
    "originator": { "type": "integer" },
    "object": { "type": "integer" },
    "node": { "type": "integer" },
    "on": { "type": "boolean" },
    "value": {},
    "out": { "type": "string" },
    "skip": { "type": "array", "items": { "type": "string" } },
    "volumes": { "type": "boolean" },
    "textures": { "type": "boolean" },
    "textureSize": { "type": "integer" },
    "track": { "type": "integer" },
    "curve": { "type": "string" },
    "key": { "type": "integer" },
    "time": { "type": "number" },
    "mode": { "type": "string" },
    "arrive": {},
    "leave": {},
    "fields": { "type": "object" },
    "values": { "type": "object" },
    "group": { "type": "integer" },
    "name": { "type": "string" },
    "color": { "type": "array", "items": { "type": "number" } },
    "director": { "type": "boolean" },
    "trackClass": { "type": "string" },
    "property": { "type": "string" },
    "props": { "type": "object" },
    "actor": { "type": "integer" },
    "remove": { "type": "boolean" },
    "length": { "type": "number" },
    "brush": { "type": "object" },
    "only": { "type": "boolean" },
    "scope": { "type": "string", "enum": ["selected", "edited", "level"] },
    "shadowSamples": { "type": "integer" },
    "skySamples": { "type": "integer" },
    "indirectRays": { "type": "integer" },
    "albedo": { "type": "number" },
    "environmentScale": { "type": "number" },
    "compare": { "type": "boolean" },
    "pathTraced": { "type": "boolean" },
    "bounces": { "type": "integer" },
    "gpu": { "type": "boolean" },
    "navOp": { "type": "string", "enum": [
        "status", "show", "hide", "pick", "deleteFaces", "cutRegion", "moveVertex", "generate"
    ] },
    "keepLinks": { "type": "boolean" },
    "findLinks": { "type": "boolean" },
    "faces": { "type": "array", "items": { "type": "integer" } },
    "vertex": { "type": "integer" },
    "index": { "type": "integer" },
    "colour": { "type": "string", "enum": ["region", "cluster"] }
}"#;

/// What the server tells the client at startup: the map of the whole tool
/// set, so an agent rarely has to list and read tools before acting.
fn instructions(headless: bool) -> String {
    let link = if headless {
        "This is a headless server: it links a game installation with game_open (game_list lists the installed ones) and answers every tool against that game's files directly. Nothing is drawn; tools that only steer a window answer with a note saying so. Start from game_list or studio_state, or pass a game folder on the command line to link it at start."
    } else {
        "This server drives the Studio window the user sees: every call that opens, selects or edits something moves the window too, and what the user does is visible to you. Start from studio_state (the game folder, the open package, the selection, unsaved files)."
    };
    format!(
        "Tempest Studio, the modding tool for the game's cooked asset packages (UPKs), assembly data, Scaleform movies (SWF), maps and mods.\n\n\
         {link}\n\n\
         Workflows:\n\
         - Explore and edit assets: studio_open_workspace (or game_open) opens a game folder, studio_open_package a package by name (e.g. MAEVE_ASSETS_SF), studio_select an object; upk_call reads and edits anything (object.get, object.set, texture.import, mesh.…). Edits stay in memory and undoable; package.save writes a file, or leave saving to a mod build.\n\
         - Assembly data (champions, items, progression): studio_open_table opens a table by name (e.g. DATA_SET_ITEMS) in the window; upk_call mcts.rows/mcts.set read and edit the same tables anywhere.\n\
         - Scaleform movies (UIs): studio_swf — movies, tree, timeline, script, edits pending until apply.\n\
         - Maps: studio_map — actors, Kismet, Matinee, volumes, nav mesh, light baking, glTF/FBX export.\n\
         - Build a mod: studio_mod builds the changed files into an installable .tempest mod.\n\
         - game_list / game_open / game_close link, list and unlink installed game folders.\n\
         Any editor's more precise docs are in its tool's description."
    )
}

/// The server's handshake answer: capabilities, identity, instructions.
pub fn config(headless: bool) -> ServerConfig {
    ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
        .with_server_info(Implementation::new(
            "tempest-studio",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(instructions(headless))
}

/// An input schema: `props` with `required` fields.
fn obj(props: J, required: &[&str]) -> J {
    json!({ "type": "object", "properties": props, "required": required })
}

/// The tools of both servers, in list order.
pub fn list() -> Vec<Tool> {
    let tool = |name: &'static str, description: &'static str, schema: J| {
        Tool::new(
            name,
            description,
            serde_json::from_value::<JsonObject>(schema).expect("the tool schema parses"),
        )
    };
    vec![
        tool(
            "studio_state",
            "What the Studio has open: the game folder, the view, the open package and its selected object, edited files (`unsaved`), the open project, and (in the window) the state of the shown view (assembly table, material preview, audio, the movie editor, the map). Call this first to find your bearings.",
            obj(json!({}), &[]),
        ),
        tool(
            "game_list",
            "The game installations found on this computer: `path` (the game root; its ChaosGame/CookedPCConsole is what gets opened), a `label` and the `version` when known. The Launcher's settings and the usual Steam library are searched.",
            obj(json!({}), &[]),
        ),
        tool(
            "game_open",
            "Link a game installation: `path` from game_list, the game's root folder, or its ChaosGame/CookedPCConsole. The window's Studio opens it (studio_open_workspace); a headless server links it, discarding any folder it had (game_close). One folder at a time.",
            obj(json!({ "path": { "type": "string" } }), &["path"]),
        ),
        tool(
            "game_close",
            "Unlink the game installation and drop everything read from it: a headless server answers from nothing until game_open links a folder again. The window's Studio keeps its folder open — open another with game_open instead.",
            obj(json!({}), &[]),
        ),
        tool(
            "upk_call",
            "Call any method of the asset backend directly: the same layer every tool of this server and the Studio's editors use. Give `method` and its `params`; binary payloads (textures, sounds, meshes, nav meshes, movie previews) come back base64-encoded as {base64, bytes} where a method's answer says so. Edits are undoable per package (package.undo) and stay in memory: package.save writes a file back (the window's file.save command saves the open package and asks first), or a mod build carries the changes away.\n\nMethods by group, with the parameters they read (a package's `path` names the file; an object is its `index`, or `object`: a name or path):\n\
             - workspace: open {dir} (the CookedPCConsole folder; answers the packages), packages, search {query, class?, limit?}, summary {path}, trim (free what closing left)\n\
             - package: open {path}, export {path, index|object} (one object as a table row), tables {path}, names {query}, create, save {path}, close {path}, dirty {path}, discard {path}, undo {path}, redo {path}, undoList {path}, rewrite {path}, verify {path}, findReplace {path, find, replace, regex?}\n\
             - object: get {path, index|object}, set {path, index|object, prop, value}, text {path, index|object}, list {path, index|object, query?, limit?}, rename, delete, copy, duplicate, replaceWith, replaceRaw, add, addProperty, addGroup, missing, deps, extract\n\
             - texture: info, preview {maxSize?}, export {out}, exportAll {dir}, import {file, format?, mips?, group?}\n\
             - mesh: info, preview, export {out}, import {file}, materials, setMaterial, ownMaterial, ownMaterials, addSlot, removeSlot\n\
             - material: preview {textureSize?}, gameShader, newInstance, setParameter, setTexture\n\
             - map: list, scene {path, streamed?}, setTransform {path, index, location? | rotation? | matrix, parent?}, palette {path?, levels?, classes?}, addActor {path, source: {path, index} | class, at? | matrix?, parent?, brush?, mesh?}, removeActor {path, index}, collision {path, streamed?}, brush {path, index}, setBrush {path, index, brush}, navmesh {path, index?}, navmeshEdit {path, index, op: deleteFaces|deleteRegion|moveVertices, faces?, moves?}, navmeshGenerate {path, index?, settings?}, export {path, out, levels?, skip?, volumes?, textures?, textureSize?}\n\
             - kismet: sequences {path}, graph {path, index}, link {path, sequence, from, to, output?+input? | variable?, remove?}, palette {path?}, add {path, sequence, example: {path, index}, x, y, originator?, object?}, remove {path, sequence, node}\n\
             - matinee: get {path, index}, list {path}, create {path, sequence?, length?, actor?, group?}, setKey {path, index, track, curve, key, time?, value?, mode?, arrive?, leave?, fields?, values?}, addKey {path, index, track, curve, time, value?, mode?}, removeKey {path, index, track, curve, key}, addGroup {path, index, name, director?}, removeGroup {path, index, group}, setGroup {path, index, group, name?, color?}, addTrack {path, index, group, class, property?}, removeTrack {path, index, track}, set {path, index, object, values}, connect {path, index, group, actor, remove?}\n\
             - light: info {path, index}, bake {path, scope: selected|level|edited, targets?, levels?, shadowSamples?, skySamples?, indirectRays?, albedo?, environmentScale?, compare?, pathTraced?, bounces?, gpu?}\n\
             - anim: info, preview, export {out}, import {file}, files, edit\n\
             - sound and video: media.preview {path, index}, media.export {out}, media.import {file}, wwise.packages, wwise.open {path}, wwise.preview, wwise.export {out}, wwise.import {file}, wwise.forObject {path, index}, wwise.owners, wwise.replacePcm {path, index, pcm (base64), channels?, sampleRate?, quality?}, sound.replacePcm {…}\n\
             - particles: particle.system {path, index}, particle.setTable\n\
             - assembly data (assembly.dat, Lang_*.dat — champions, items, progression): mcts.open {dir?}, summary, doc {doc}, table {doc, table}, rows {doc?, table, offset?, limit?, filter?, sort?, desc?}, row {doc, path}, rowFull {doc, path}, set {doc, path, field, value}, setMany, deleteMany, setHeader, insert, addRow, usages, delete, undo {doc}, redo {doc}, discard, save {doc}, icons, idRange, nextIds, create {kind: item|device|card|champion|skin, template, name, description?, picture? (PNG/DDS file: a new icon), listed?, hide? (bot giving up its champion select button)} or {kind: map, file, name, mode, dir?, picture?}, check {item | device | bot | map} (what it lacks to show in the game), serverRows, vendor, vendorAdd, currencies, sale {item | bot} (what players pay), setSale {item | bot, sale: \"usual\" | \"never\" (nobody can buy it) | [{currency, price}, ...]} (sale also goes in create), collection, collectionAdd, collections, choices {kind: bot|device|item|collection, bot?, itemType?, query?, limit?}, picture {template | map: true} (the picture a new one replaces, and its size), find, messages, setMessage, validValues, scaffold, close\n\
             - mods and changes: mod.dir, mod.changes (every changed file, saved or not), mod.cook {dir, id, name?, version?, authors?, readme?, icon?, dependencies?, items: [{id, source, target, kind, mode}], compression?, extras?}, mod.upgrade, mod.preview {items}, mod.match, mod.forgetCopy, mod.addCopy, delta.status, delta.record, delta.reset {path}, delta.info, delta.create, twrk.save, twrk.read {path}, twrk.apply {path}\n\
             - scripts: script.source {path, index} (decompiled UnrealScript of an object), script.compile {dir} (a scripted mod project), script.export, batch.plan {dir, recursive?}, batch.run {dir, recursive?} (import a folder of assets into matching packages)\n\
             - movies: swf.info {path, index, edits?}, swf.tree, swf.timeline {sprite?}, swf.character {id}, swf.script {loc | tag}, swf.compile {source | pcode}, swf.addImage, swf.export {out, format, target?}, swf.apply {edits}, swf.preview {target}, swf.player, swf.bytes, swf.libraries — see the studio_swf tool, which wraps these with places and pending edits",
            obj(json!({ "method": { "type": "string" }, "params": { "type": "object" } }), &["method"]),
        ),
        tool(
            "studio_open_workspace",
            "Open a game folder (the game's root or its ChaosGame/CookedPCConsole): the window's Packages view lists its packages; a headless server links it (the same as game_open).",
            obj(json!({ "dir": { "type": "string" } }), &["dir"]),
        ),
        tool(
            "studio_open_package",
            "Open a package of the open folder by name (e.g. MAEVE_ASSETS_SF): the window shows it in the Packages view; a headless server loads it and answers its tables (the same data studio_state reports).",
            obj(json!({ "package": { "type": "string" } }), &["package"]),
        ),
        tool(
            "studio_select",
            "Select an object of the open package by export index or name: the window's inspector shows it; a headless server records it as the selection (what studio_swf and studio_map pick up when a call names no object) and answers the object's summary.",
            obj(json!({ "index": { "type": "integer" }, "name": { "type": "string" } }), &[]),
        ),
        tool(
            "studio_set_mode",
            "Show a view: home, champions, items (cards, talents, abilities, cosmetics), menus (the interface by screen), packages, assembly, audio, map, mod (what changed) or share. The window switches; a headless server only records the mode (reported by studio_state).",
            obj(json!({ "mode": { "type": "string", "enum": ["home", "champions", "items", "menus", "packages", "assembly", "audio", "mod", "share", "map"] } }), &["mode"]),
        ),
        tool(
            "studio_commands",
            "Every command of the Studio window: id, title, group, keys, whether it can run now. (A headless server has no commands.)",
            obj(json!({}), &[]),
        ),
        tool(
            "studio_run_command",
            "Run a Studio command by id (from studio_commands). Commands that ask a question open a dialog the user answers. (A headless server has no commands: save with upk_call package.save, build with studio_mod.)",
            obj(json!({ "id": { "type": "string" } }), &["id"]),
        ),
        tool(
            "studio_open_table",
            "Open an assembly table (e.g. DATA_SET_ITEMS, in the window's Assembly view), optionally at a row index; a headless server answers the table's rows (`mcts.rows`). Rows are edited with upk_call mcts.set / mcts.setMany.",
            obj(json!({ "table": { "type": "string" }, "row": { "type": "integer" }, "doc": { "type": "string" } }), &["table"]),
        ),
        tool(
            "studio_screenshot",
            "A PNG of the Studio window as it is on screen (bring it to the front first if other windows cover it), scaled down to `maxWidth` pixels (default 1280, 0: full size); `out` also saves it to that file. Only the window's server has a window; a headless server answers with an error — export what you need to see instead (texture.export, mesh.preview, swf.export, map.export).",
            obj(json!({ "maxWidth": { "type": "integer" }, "out": { "type": "string" } }), &[]),
        ),
        tool(
            "studio_close_dialog",
            "Close the open dialog, wizard or palette. (A headless server has none.)",
            obj(json!({}), &[]),
        ),
        tool(
            "studio_project",
            "The mod project of the Studio window: status (name, file, state; `shared`: what somebody else changed too and waits for an answer, files that could not be read, the git branch and what is not shared yet), save (writes its folder and loads what others changed in it), close (saving first). A headless server has no project: build the changed files with studio_mod instead.",
            obj(json!({ "action": { "type": "string", "enum": ["status", "save", "close"] } }), &["action"]),
        ),
        tool(
            "studio_swf",
            "The Scaleform movie (SwfMovie) editor, the same one the window shows (every call selects the movie, so it follows; a headless server edits the same data with the same calls). A movie is `index` or `object` (export path or name) of the open package (open it with studio_open_package), else the selected export. Every action first goes to `sprite` (0: the root timeline, else a sprite character id), `character` (any character) or `node` (movie, frames, texts, scripts, images, linkage, tags), then to `frame`; the place is kept between calls. Actions: `movies` (movies of the open package; with `query` also the workspace's), `open` (go somewhere, `depth` selects an object), `status` (movie summary, place with breadcrumb and selection, pending edits, hidden layers), `tree` (character dictionary: id, kind, linkage names, bounds, deps/usedBy; filter `kind`, `query`, page `limit`/`offset`), `timeline` (display list of the open sprite at the frame: depth, character, name, x/y in pixels, scaleX/scaleY as factors, rotation/skew in degrees, alpha in %, bounds, tags, edited, hidden; plus frame labels and frame scripts), `info` (`section`: texts, scripts (every script with its `key`), images with their external file names, linkage, tags; `query`, paging), `script` (script `key`: decompiled ActionScript 2 `source`, `pcode`, and `problems`). Edits are pending until `apply`, like in the editor: `edit` the object at `depth` of the open sprite and frame (`x`, `y` absolute or `dx`, `dy` relative pixels, `scaleX`, `scaleY`, `rotation`, `skew`, or a raw `matrix`; `alpha` 0–100; `name`, empty removes it; a raw colour transform `cxform` {mul, add}, null removes it), `remove` the object at `depth`, `revert` its pending edits, `text` (`kind` text: an edit-text field's initial text by its `tag`; string: script string `index` of script `tag`; image: external image file name of `tag`), `setScript` (script `key` replaced by ActionScript 2 `source` or by `pcode`; compiled first, errors name the line), `layers` (`hide`/`show`/`solo` depths, `showAll`: the editor's render only, never written), `apply` (writes the pending edits into the package as one undo step; then save with the file.save command or upk_call package.save, or build the mod), `discard`. Characters (pending until `apply`): `character` (what the editor shows of `character`: a shape's colours and line widths with their keys, a font's glyphs, a static text's records, an edit-text field's properties and usable fonts, a sound's format), `shapeStyle` (`character` shape, `styleKey`, `value` `#rrggbbaa` or a width in pixels for `width:` keys), `shapeSvg` (redraw a shape from `svg` or an SVG `file`, fitted into its bounds unless `fit` false), `editText` (`character` edit-text field, `props`: bounds, font, fontClass, height (px), color `#rrggbbaa`, maxLength, align, margins, indent, leading, variable, the flags…), `staticText` (`character` static text, `record`, new `text` and/or `color`), `addGlyphs` (`character` font, `chars` from the TrueType/OpenType `file`). `export` (`file`; `format` svg (default) or png (`scale`) of `character`, of `frame` of `sprite`, or of a root `frame`; ttf for a font, sound, binary; pending edits included). `compile` (check `source` or `pcode` without a movie). Images (written at once, undoable): `addImage` (`file` PNG/DDS → a new Texture2D named `texture`, its DefineExternalImage2, with `shape` (default true) a shape drawing it, and with `place` (default true) placed on the open sprite and frame at `x`, `y` with instance `name`; pending edits are applied with it), `replaceImage` (`file` into the texture of the image `character` or `tag`), `exportImage` (that texture to `file`, .png or .dds).",
            obj(json!(serde_json::from_str::<J>(SWF_PROPS).expect("the studio_swf schema parses")), &["action"]),
        ),
        tool(
            "studio_map",
            "The map editor (a persistent map and the sublevels it streams), the same one the window shows (a headless server edits the same levels with the same calls; anything purely visual answers with a note). `list`: packages holding a level (`persistent` ones stream sublevels). `open` {path}: open a map (path or name). `levels`: its levels with actor counts per category (playerstart, botfactory, spawn, mesh, trigger, blocking, volume, light, sound, emitter, gameplay, navigation, info, other) and unsaved state. `actors` {category?, filter?, level?}: actors (level, export, name, class, category, location, rotation, info such as TeamIndex), at most 500. `select` {level, export}: select an actor. `move` {level, export, location?, rotation?}: set an actor's Location (Unreal units, X Y Z) and/or Rotation (Pitch Yaw Roll, 65536 = 360°); for a mesh inside a StaticMeshCollectionActor the component's Translation/Rotation; an edit of that level package. `show` {categories?, levels?, shading?}: hide/show categories or levels (true = visible), shading lit|unlit|untextured|wireframe — the window only. `kismet` {level, sequence?}: the level's Kismet sequences and one sequence's nodes (connectors with their links). `link` / `unlink` {from, to, output+input | variable}: connect or break a Kismet link in the shown sequence. `palette`: the kinds of Kismet nodes the game uses. `addNode` {nodeClass, x?, y?, originator?, object?}: add a node of that class (copied from an example, links emptied) to the shown sequence; an event fires from `originator` (an actor export of the level), an object variable holds `object`. `removeNode` {node}. `actorPalette` {level?, classes?}: the kinds of actors the workspace's levels place (`inMap`: an example in this map), or with `classes` every placeable class. `addActor` {level?, actorClass | export | newClass (+ mesh?), location?, brush?}: add an actor to a level (default: the persistent one): a copy of `export` (an actor of that level, or a mesh of a collection) or of the example of `actorClass`, or a new actor of `newClass` built from its class defaults with `mesh` {path, index} on its mesh component, a volume class shaped by `brush` (default a 256 cube); at `location` (Unreal units), else where the window looks (a headless server needs `location`); returns the new export, selected. `removeActor` {level, export}. `heavyWalls` {on?}: actors flagged m_bCanBaseOn False (rooftops; on walls, heavy walls); `canBaseOn` {level, export, value}: set the flag. `export` {out, levels?, skip?, volumes?, textures?, textureSize?}: the map as .glb or .fbx (by `out`). `matinee` {level, export}: open a SeqAct_Interp's timeline (groups, tracks, keys, driven actors); `setKey` {track, curve, key, time?, value?, mode?, arrive?, leave?, fields?, values?}, `addKey` {track, curve, time, value?, mode?, values?, fields?}, `removeKey` {track, curve, key} edit it (`curve` is a curve's `path` from the timeline; modes CIM_Linear|CIM_CurveAuto|CIM_CurveAutoClamped|CIM_CurveUser|CIM_CurveBreak|CIM_Constant; `fields` {member: text} for timed keys such as EventName `'Name'`; `values` {other curve path: value} for the same key of the track's other curves); `setInterpMode` {track, curve, key, mode} and `setTangents` {track, curve, key, arrive?, leave?} are shorthands; `keyAtPlayhead` {track}: a key at the preview time (a move key from where its actor is placed; a headless server keys from the actor's placement, having no preview). `matinees` {level}: the level's Matinee actions. `newMatinee` {level?, actor?, length?, sequence?}: a new Matinee with a group and relative move track driving `actor` when given. `addGroup` {name, director?}, `removeGroup` {group}, `setGroup` {group, name?, color?}. `addTrack` {group, trackClass, property?}: InterpTrackMove, Event, AkEvent, Sound, AnimControl, Toggle, Visibility, Fade, Director (director group only), FloatProp/VectorProp/ColorProp (`property` e.g. Brightness, DrawScale3D, LightColor), FloatMaterialParam/VectorMaterialParam (`property` = the parameter); `removeTrack` {track}. `setProps` {object, props}: properties of the action (bLooping, PlayRate, bForceStartPos…), the data (InterpLength, EdSectionStart/End), a group or a track (bDisableTrack, MoveFrame, RotMode, LookAtGroupName, TrackTitle). `connect` {group, export, remove?}: make an actor of the timeline's level driven by a group. `matineeTime` {time}: preview the timeline at a time (the window draws the poses; a headless server only records it for keyAtPlayhead). `collision` {on?, only?}: draw collision (volumes' convex hulls, meshes' simple collision or triangles, coloured by what they block) over the window's view, or instead of it with `only`; returns counts by kind:blocks, the volumes and the meshes whose simple collision has no body setup. `brush` {level, export}: a volume's shape. `setBrush` {level, export, brush}: rebuild a volume's shape: {kind: box (x, y, z, hollow, wallThickness) | cylinder (z, outerRadius, innerRadius, sides, alignToSide, hollow) | cone (z, capZ, outerRadius, innerRadius, sides, alignToSide, hollow) | sphere (radius, sphereExtrapolation 1-5) | mesh (mesh {path, index} or {object}, fit hull|bounds) | hull (points) | polys (polys)}. `bake` {scope: edited (default) | selected (level+export, else the selection) | level (levels), shadowSamples?, skySamples?, indirectRays?, albedo?, environmentScale?, compare?, pathTraced?, bounces?, gpu?}: bake static light maps into new light map textures of the levels, one undo step per level; `pathTraced` traces several `bounces` (default 3) coloured by the materials' diffuse textures, `indirectRays` paths per texel (a headless server traces on the CPU: it has no GPU context). `lightInfo` {level, export}: a mesh's light map. `navmesh` {navOp?, faces?, vertex?, location?, index?, colour?, keepLinks?, findLinks?}: the persistent level's Havok nav mesh: status (default) | show | hide | pick | deleteFaces | cutRegion | moveVertex (`vertex` to `location`, Unreal units) | generate (a new mesh from the level's collision; `keepLinks` moves the old jump links onto it, `findLinks` adds drop-downs from the ledges, both default true; the answer's `generated.links` counts them); `index` picks the nav mesh actor when the level has several. `undo`: take back the last map edit (`path` of the package to undo, else the one last edited). Save with the file.save command or upk_call package.save.",
            obj(json!(serde_json::from_str::<J>(MAP_PROPS).expect("the studio_map schema parses")), &["action"]),
        ),
        tool(
            "studio_mod",
            "The Mod view: status (the changed files and their problems — what would ship), refresh, build. In the window, a build goes into the open project's builds/ folder; a headless server writes where `out` says (a .tempest file), staging and packing like the window does and signing when a key is installed. Publishing is left to the user.",
            obj(json!({ "action": { "type": "string", "enum": ["status", "refresh", "build"] }, "out": { "type": "string" } }), &["action"]),
        ),
    ]
}
