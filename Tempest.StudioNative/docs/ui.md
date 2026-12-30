# Native Studio: ui

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Shell and commands

Shell (`src/studio.rs`): a header (Back/Forward, the search field opening the palette, Undo, Redo,
Create), the **side menu** (`nav.rs`), window tabs (`tabs.rs`), the page, a status line (guidance when
switching views, Undo/Redo notices), notifications (`Studio::toast`; error toasts get a what-to-do
sentence from `ui::explain_error`) and the native menu bar (`menus.rs`: one menu per command group,
**Quit** keeps every window's work first). OS minimum window size 960×640 pt.

The side menu, top to bottom: the mod being made (name, save state, switch/open/name/close), Start;
**My mod**: Changes, Details & publish, Share or Sync with others; **Change the game**: Champions,
Items & cards, Sounds, Maps, Menus & HUD; **Advanced**: All game files, All data tables; at the bottom
**Build & install** (the one primary action, from every page: a build that fails opens Changes and
says why under Last build), the game folder, shortcuts and settings. In a narrow window (under
1120 pt at normal text size) or folded (`prefs.nav_small`) it is a rail of icons. A place is a `Place`
(`studio.rs`); `go` shows one, `record` puts it in Back's history, and tabs of one page refine a step
instead of adding one.

**Where work lives**: every change is kept in "your mod". Without a project it is an unnamed draft
(the recovery `.twrk`, written about 2 s after edits settle, never over an earlier session's draft
still offered in the banner); **⌘S** saves the project or, without one, opens Name your mod (the
project dialog, which takes the draft's changes in). ⌘S never writes into the game folder: writing
in place is the advanced "Patch the game…" (`write_to_game`/`save_packages`, a danger confirmation
saying only the launcher's Verify game files puts originals back; Settings ▸ Ask before overwriting
game files). The UI says **changes** (not edits or unsaved), **game files** (packages), **game
data** (the assembly tables), **sounds**, **Build & install** (not cooker).

**First run** (`welcome.rs`, `games.rs`): the welcome screen lists the games found on the computer
(Tempest Launcher instances from `com.lowrezstudio.tempest/settings.json`, last played first, then
Steam libraries' Paladins), one Open each; a folder that fails to open shows its error inline.
After a folder opens the **Start page** (`home.rs`, `View::Home`) shows unless the last place is
restored: six task rows (champion look → Champions, stats and cards → Game data on `DATA_SET_DEVICES`
row 0, sounds → Sounds, maps → Maps, menus and HUD → the palette's curated Menus & HUD `@ui` scope,
something new → Create), a Your mod card, How it works in three steps, and the other mods.

**Champions** (`champions.rs`, `View::Champions`): every champion by portrait; for one, a page with
tabs: Skins, Abilities, Cards & talents, Health & speed, Sounds (`render_champion_sounds`) and Game
files (packages by prefix with their role, `package_role`). A skin unfolds its own files:
`object.deps` of `<group>.skinreferencer<part item>` in `<PREFIX>_ASSETS_SF` less those of
`<group>.botreferencer<bot>`, each opening in the package editor. The default skin leads the list: no
collection sells it (`defaults` of `mcts.collections`), and its files are the base ones (`of_default_look`).

**Hidden and unreleased content** (`prefs.show_hidden`, `Cmd::ShowHidden`, one `hidden_switch` with a count over every
list that leaves some out): champions not in the champion select (`hidden` of `mcts.choices {kind: "bot"}`), skins no
collection holds, and things the makers named as tests or removed (`leftover` of `mcts.catalog`). The palette follows it.

**Items & cards** (`items.rs`, `View::Items`): cards, talents, abilities, cosmetics and hidden parts by
name (`mcts.catalog`), and a page for one: picture, texts and the numbers people change first
(`thing.rs`, `mcts.thing`), then its whole row. **Menus & HUD** (`interface.rs`, `View::Menus`): the
interface movies by the screen they are. **Maps** (`map/gallery.rs`, `map/names.rs`): by name and mode
while none is open. Small pictures come from `thumbs.rs` (`Studio::thumb`, asked for while drawing, read
in batches with `mcts.thumbs`). **Share** (`share.rs`): [Mods/workspaces](mods-and-workspaces.md).

Every action is a `Cmd` (`commands.rs`: title, group, keys, `enabled`, `run`): key bindings, the
palette's `>` mode, the menu bar and the F1 shortcut list read it. ⌘F (`FindInView`) focuses the
filter of the view on screen, ⌘⇧F searches every package; Undo is ⌘Z and Redo is ⌘⇧Z (Ctrl+Y
elsewhere) through `package.undo`/`package.redo`, `mcts.undo`/`mcts.redo`, Wwise `.pck` sound
replacements, a map's levels and a movie's pending edits. The palette (`palette.rs`, with `All`,
`Files & tables`, `Menus & HUD`, `Objects (#)` and `Commands (>)` scopes) is also the picker of
every "choose an object" question (`Pick`: copy to, replace with, slot material, texture parameter,
instance parent, copy from, template), searched with `workspace.search {isA}`.

**Look** (`ui.rs`): frame surfaces (header, side menu, status line: `title_bar` = Catppuccin
crust), side panes (`sidebar`, mantle), work area (`background`, base), raised cards and inputs
(`secondary`). The accent is for one primary action per surface and the selection; toggles are
ghost buttons with `.selected`. Shared pieces: `pane_header` (32 pt min, sentence case), `toolbar`
(36 pt min), `row_h` (scales 24 pt list rows with text zoom), `badge` (20 pt min), `section`,
`hint`, `empty`/`loading`/`error` states, `kbd`, `mono()` (the platform's monospace). Muted text
(`#a5acc7` in Mocha, `#52556d` in Latte, kept at full opacity) and Latte's darkened primary
(`#3e50d8`) and category tones achieve ≥ 4.5:1 across every surface, including `surface0`,
`list.active` and `selection` (`#b4befe33` in Mocha).

## Settings

**Settings** (⌘,, `settings.rs`, `prefs.rs` → `<config>/tempest-studio-native/settings.json`): `Section`s on the left,
`card`s of `row`s (name, one line, control on the right) in a page of one height; a new setting is a `row`. Theme
dark/light/system, the Studio's own title bar (on by default: the header is the title bar, under
macOS's traffic lights; on Windows the header is the window's drag area with our own caption
buttons sized and drawn like the system's (`windows_caption` in `studio.rs`: 46 px wide, the bar's
full height, Segoe MDL2 Assets glyphs, red close, `WindowControlArea::Min/Max/Close` so Windows
handles them and shows Snap layouts); on Linux wrapped in gpui-component's `TitleBar`; the bar has a
definite height (2.5 × the font size, at least 40 px) so the buttons fill it; off: the system's
title bar, read when a window opens), ask before saving in place (the save dialog also has Don't ask again), reopen the
last package/object/view per game folder, forget recent folders, unpin. Per folder the Studio
remembers pinned packages (pinned to the top, context menu), recently opened packages (listed first
in ⌘P) and the last place. Package context menu: Pin, Copy the file path, Show in Finder; export
menu and ⌘⇧C: Copy the object path (`Tables::object_path`); the package list's **Edited** switch
shows only edited packages.

## Theme

**Theme**: Catppuccin Mocha/Latte like the Electron apps (`themes/catppuccin.json`, loaded into the
gpui-component registry by `prefs::theme_mode`), text size ⌘=/⌘−/⌘0 (`prefs.zoom` → the theme's font
size, the root's rem).

## Multiple windows

**Windows**: New window (⌘⇧N) opens another window with its own backend (`studio::open_window`);
files opened from the OS (`on_open_urls`) go to the active window (`Studio::open_path`: `.twrk`,
`.upk` with its folder, or a folder), else a new one.

## Pane layout

**Panes** (`studio/layout.rs`, one `layout::Shared` per window read by the Packages, Assembly, Audio
and Map views): ⌘B folds the side pane away (package list, assembly files, `.pck` list, the map's
levels), ⌘J the second one (object list, row pane, events, the map's inspector); under 1120 pt the
window is compact: the side pane stays folded and ⌘B shows it over the view (a click beside it, or
opening a package or table, closes it); dragged widths are kept per group in `prefs.panes` (`main`,
`assembly`, `audio`; the map keeps `map_panes`). The Assembly grid pins the id and name columns
(`Assembly::pinned`, as in Electron: drawn over the scrolled cells at the sideways offset, never
hidden by the column chooser). The Mod view asks which game file an added file with an unknown name
replaces, or ships it as a new file.

Commands also cover: Open package file (⌘O), Export a copy (⌘⇧S), Search every package (⌘⇧F),
Next/Previous tab, Zoom in/out/reset, Toggle theme, Check for updates, MCP server, Package info,
Rewrite, Prepare a mod folder (advanced), Export the class sources, Show the mod's folder, Discard
all changes, and the game data's (`Asm*`). The palette lists the assembly's tables
with the packages, and `@` in the Assembly view filters the rows of the table on screen.
