# Native Studio: assets

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Packages and asset previews

Packages view (`packages.rs`, `inspector.rs`, `actions.rs`, `dialogs.rs`): package list and export
tree with keys and context menus, inspector (properties edited in place: Enter or leaving the field applies, Escape
cancels; structs and arrays fold, nested ones and arrays over 64 elements start folded
(`model::unfolded`); array ops, add a property or a field of a tagged struct (`object.missing {at}`);
a note for exports that did not parse or are empty; References, Source, Dump (`object.text`)), object actions (rename, duplicate, copy to, delete, export/replace by
kind: texture, mesh, sound/movie `media.*`, animation, raw), New package, Add to the package (from a
file with a model object, copy from another package, material instance, group), Replace with, Find
and replace, Batch import, Discard, Check (`package.verify`). Previews: texture, mesh (`mesh.rs`
viewport over `mesh_view.rs`: wgpu off-screen into a canvas; LODs and per-LOD vertices, triangles
and section materials from `mesh.info`, textures, wireframe, Fit) with
its material slots, material (`material.rs`: sphere, parent chain, textures with Change…/From a
file…, scalars and colours edited, New instance; slots: Change…, Preview… (`mesh_preview`: the
slot drawn with a material of any package, passed as `materials` `{path, index}` to `mesh.preview`
and `material.gameShader`, the mesh unchanged; Keep / Stop per slot, `Cmd::StopMaterialPreview`),
Make it this mesh's own, Own materials for every slot, add/remove slot). Game shaders (`game_material.rs`): the material
sphere and each mesh section are drawn by their material's compiled shaders (`material.gameShader`,
translated to WGSL; a `GamePass` per material, constants filled by name each frame, one directional
light and a sky that follow the camera, no fog, white renderer textures; materials compiled for
skinned meshes get the lobby's key light, about four times a level's, since the character master
materials quarter their direct diffuse: Evie's skin01 looked tanned under the level's); the toggle is
`Cmd::GameShaders` and the "Game shader(s)" button. Materials whose uniform expressions read the clock
redraw at 30 fps. The mesh view feeds them the GLB's tangents in the game's space (mirrored, so the
sign flips) and the same camera through `to_gltf_matrix`; sections without a compiled map stay base
colour, and the button's tooltip says why. `Params::runtime` pins what the game drives at run time
(the lobby selection glow off). Shader model 5 by default (`Cmd::ShaderModel` switches to 3, kept in
`prefs.sm3`, read through `game_material::platform()`); constants are written by byte offset. Sound (`sound.rs`: waveform, rodio playback via
`src/audio.rs`, editor trim/fades/gain/normalise/channels/quality → `sound.replacePcm`; the same
editor on a Wwise medium, `sound::Slot::Wwise` in `Studio::ww_sound` → `wwise.replacePcm`, undoable
as a `WwiseStep` like a replacement from a file), Wwise (`wwise.rs`: AkEvent/AkBank media named by
role, the ability the event belongs to, play/edit/export/replace), animation (`anim.rs`: `anim.preview` GLB
skinned on the CPU in `MeshView::set_time`, play/scrub/speed/loop, notifies, mesh and sequence
pickers).

## Creation wizard and asset interaction

**Create** (⌘N, header button, `wizard.rs`): one stepped wizard for everything new: texture / static
mesh / skeletal mesh / sound / UI movie from a file (drop or pick; `object.add` modelled on an
object of the kind, offered from the open package then searched), material instance (parent, then an
image per texture parameter, each a new texture made like the one it replaces +
`material.setTexture`), copy of any object (`object.copy` + rename), package, group, and game
content (skin, champion, ability, card, cosmetics, map; see [Assembly](assembly.md): `mcts.create` with the champion and template picked by
name from `mcts.choices`, a backend method listing bots (champions = Champion Vendor 475 entries), a
bot's devices, items or skin collections with INT names). The package `+`, Add to the package, New
package, Add group and the Assembly's New content open it. **Scripts** section: a Lua script
(`Starter`: game event, console command, key binding or empty; written as `<name>.lua` into the open
project's `mod-files/scripts/`, else a folder picked on Create, then revealed) and an UnrealScript
class (name, parent, script package, TgGame first; `script.compile {create: true}`: the package's
decompiled sources plus the new class are compiled, the rebuilt package replaces the open one as an
unsaved edit, `added` is the new class's export and its Source tab opens). The wizard window has a
fixed size (880×720; the step body scrolls). In the object tree a group (folder) opens on a click
and closes on the next click of the selected group; other objects with children still toggle on a
double click. Inspector header: class icon, name (double-click renames), class and group, Export /
Replace and a ⋯ menu; Export and Replace ask their options first (format, mip, LOD, every sequence;
compression, mips, alpha, padding) in `actions.rs`. Raw engine data is folded under Technical
details; empty `None` placeholder exports are left out of the tree; export rows have class icons and
readable class names (`pretty_class`, `class_icon`). Texture preview (`texture.rs`): Fit / 1:1 / 2×,
any stored mip, dark / grey / light background, size, format and where the mip lives. Mesh viewport
(also the material sphere and particles, `mesh::Viewport`): drag orbits, right-, middle- or ⇧-drag
pans (`Camera::pan`, in the scene's own space so it stays put while orbiting; the game-shader sphere
is Z-up left-handed, so its yaw runs the other way, `game_material::eye_dir`), F or double-click
fits; the toolbar over it keeps its presses (no fit or drag from its buttons); ⌥←/⌥→ stay Back and
Forward. The wheel zooms without scrolling the pane, the background follows the theme;
`studio_state.meshCamera` and `material.game.camera` give the cameras. **Audio** view (⌘4,
`audio_view.rs`): Files / Champions / Items. Files: every `.pck` of the folder and its subfolders
(`ui::folder_mark`, as in the package list; the empty packages the folder keeps for `English(US)/`
are hidden). Champions and Items (`wwise.owners`, read once): a champion's voice lines, abilities,
weapon, quick chat and skins (the Champions view's Sounds button opens it), or an item's sounds,
opened together (`wwise.open {banks}`) with a section per file (`sound_names::bank_label`: kind and
skin name). Events by name, the media of one event or all, Play / Edit / Export / Replace; the editor
sits above the sounds. **Settings ▸ Name sounds by what plays them** (`prefs.sound_names`, on by
default, `Cmd::SoundNames`): events in words (`title`) with their ability, card or skin, sounds by
role (`sound_names::when_text`: heard by enemies / by you and your team, `2 of 5`, `on grass`),
exports named after them; off: the game's event names and ids. Package info (package context menu). A linked recovery workspace file every
2 minutes with unsaved edits outside a project (`recovery/<hash>.twrk`, offered in a banner when the
folder opens). A `.upk` argument opens its folder and the package. Assembly toolbar: New content,
row add/duplicate/delete icons, ⋯ (Skins, Champion vendor, Export mod folder, Undo, Discard).
Animation preview: notifies listed by class and name (Go, To the playhead, Copy at the playhead,
Remove) and dragged on the timeline (`anim.edit` notifyMove/notifyAdd/notifyRemove), **Edit the
sequence…** (trim frames, new length, RateScale), Replace asks which animation of a file holding
several (`anim.files`, `pending_anim_pick`). Mesh and animation viewports: **Grid** (at the mesh's
feet, round step) and **Skeleton** (the first skin's joints, posed with the animation) as line lists
drawn by a second pipeline in `mesh_view.rs`. Script **Source** is highlighted with gpui-component's
syntect backend (`syntect` feature, the Java grammar). Assembly grid: ⌘/⇧-click marks rows (an edit
sets every marked row, `mcts.setMany`; Delete deletes them, `mcts.deleteMany`), ⌘C copies rows as
JSON (`mcts.rowFull`), ⌘V appends them with fresh ids (`mcts.addRow {row}`), Copy as tab-separated
text, a column chooser (eye button, hidden columns per table in `assembly-columns.json`).

## Particle preview and editing

**Particles** (`studio/particle.rs`, simulation `src/particles.rs`, drawing `src/particle_view.rs`):
any ParticleSystem, emitter, LOD level or module export previews the whole system
(`particle.system`; selecting another export of the same system keeps it running and points the
panel at it): the Electron `particles.ts` simulation ported (same modules, same mulberry32 seeds,
unit-tested), sprite emitters as instanced quads (camera-facing or axis-locked, base texture,
sub-UV, one pipeline per blend mode: translucent, additive, modulate, masked, opaque), mesh emitters
as an instanced lit mesh from `mesh.preview` (the required module's texture with
`bOverrideMaterial`), on the mesh viewer's device (`mesh_view::draw_frame`/`view_proj`/`grid` are
shared; `mesh::Scene` makes the viewport generic over `MeshView` and `ParticleScene`). Play/Pause,
Restart, speed, Loop, Grid, Fit (framed once 0.6 s in); the emitter list (show/hide in the preview
only, counts, a "partial" mark whose tooltip lists the modules not simulated) scrolls on its own;
modules of the chosen emitter (double-click selects it in the package); the chosen module's
distributions as curve cards: drag a point (the range is frozen while dragging), click a point to
type its value, points (resample keeping the span), time scale, start; drafts drive the preview live
(`particles::Drafts` over the system JSON), Revert, Apply (`particle.setTable`, the module's JSON
replaced by the reply, unsaved like any edit; undo reloads the preview). Driver: `particles
pause|play|restart|fit|step <s>|emitter <n>|module <n>|set <curve> <entry> <k> <v>|apply`;
`studio_state.particles` lists emitters with counts, the chosen module's curves, drafts and the
focused graph's points in window coordinates.

## Source, tools and menus

Script **Source** (`inspector.rs`): the class's decompiled text in an editor; an edit is a draft kept
per (package, class) while the window lives (`Studio::drafts`), with a "modified" mark and Revert;
the caret goes to the selected member (`member_line`) or to a compile error's line; Compile (⌘Enter)
lists warnings. **Tools** (`tools.rs`, all commands): Open package file… (⌘O; a package outside the
folder joins the list), Rewrite compressed / uncompressed (`package.rewrite`), Export the class
sources (`script.export`), Prepare a mod folder (`mod.dir`, `delta.status`/`delta.record`), Extract
the raw data (`object.extract`), Discard all, Toggle theme, Show the project folder; Package info
has Imports… and Names… (filtered virtual lists, `package.names`). Export menu: also the path inside
the package, Extract the raw data, Add next to it. Tabs have a menu (Close, Close the others, Close
those to the right, Duplicate). Welcome: recent folders and projects can be removed or cleared, a
folder opens in a new window, Open a package file.

GLB reading (`map_render::parse_glb`, `MeshView::new`) skips primitives, skins and animation tracks
whose accessors hold no element: `gltf`'s readers underflow on them (a panic in debug builds) and
wgpu refuses an empty buffer slice (a panic in release builds). Meshes with a section of no
triangles (Shootingrange's) are why.
