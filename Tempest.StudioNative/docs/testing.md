# Native Studio: testing

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## MCP server

**MCP server** (`src/mcp/` on rmcp, UI dispatch in `studio/mcp_tools.rs`): `tools.rs` is the tool
table both servers list, so an agent meets one API whatever serves it — `studio_state`,
`game_list`/`game_open`/`game_close` (list, link, unlink game installations; a headless server
answers from nothing until a folder is linked, the window keeps its folder on close),
`upk_call` (straight to the backend, binary payloads as base64; its description is the backend's
whole method catalog — read it before calling), `studio_open_workspace`, `studio_open_package`,
`studio_select`, `studio_set_mode`, `studio_commands`, `studio_run_command`, `studio_open_table`,
`studio_screenshot`, `studio_close_dialog`, `studio_project`, `studio_swf`, `studio_map` ([map
reference](maps.md)), `studio_mod` (status/refresh/build). The window's server (`windowed.rs`) serves
Streamable HTTP on `127.0.0.1:1423/mcp` (`TEMPEST_STUDIO_MCP_PORT`, first window
only) — a client must accept both `application/json` and `text/event-stream` (replies arrive as
SSE data frames, error statuses as plain JSON) — bearer token per run written with the URL to
`<config>/tempest-studio-native/mcp.json` and shown
in Settings with the `claude mcp add` command; other paths answer 404 with a hint, a wrong or missing
token 401. `upk_call` and `game_list` answer straight from the backend, `studio_screenshot`
(`src/screenshot.rs`: the OS takes the window, `screencapture -l` on macOS, `PrintWindow` on Windows,
none on Linux yet; PNG scaled to `maxWidth`, optional `out`) is answered as an image content block,
`studio_swf`/`studio_map` run in phases (an action on the UI thread, then once no work is in flight
the answer read, a backend call made or a picture rendered), everything else runs on the UI thread
through a channel and answers once no work is in flight; calls run one at a time.

The headless server (`headless.rs`) is `tempest-studio mcp [game folder]` — no window, its own
backend, the folder linked at start: stdio by default (an MCP client launches it as its child, it
speaks until its input ends, anything logged goes to stderr), `--transport http://host:port[/path]`,
or `--host`/`--port` with `--path` (default `127.0.0.1:8744/mcp`, serves until killed, no token: it
binds where it is pointed). It answers every tool against the linked game directly — window-only ones
(screenshot, commands, dialogs, the project) with an error naming the alternative; light bakes trace
on the CPU.

## Test driver

**Test driver** (`src/driver.rs`, `scripts/drive.py <steps> <out dir> [game dir|.twrk]`): with
`TEMPEST_DRIVE=1` the app reads steps from stdin, runs each, waits until no work is in flight,
prints `ok`; steps are input events (`key cmd-k`, `type …`, `click x y [right|double|cmd…]`, `click
@probe` on elements marked with `driver::probe(name)` (probes and input events share the window's
coordinates: the content runs under the transparent title bar), `@probe:x,y` for a point that far
from a probe's top-left corner (clicks, moves and both ends of `drag`), `drag`, `scroll x y dy
[dx]`, `size w h`, `wait ms`, `probe <name>` prints where one is, `forget` drops the probes seen so far, so the next `probe` finds only what is on screen) or app steps (`package <name>`, `select <index|name>`, `run <command
id>`, `view home|champions|items|menus|packages|assembly|audio|map|mod|share`, `tab props|refs|source`, `palette <prefix>`, `query
<text>`, `pick <row>`, `set <prop>=<value>`, `meshwire`, `meshlod <n>`, `meshpreview <slot> <package> <export>|stop`, `material own-all|own
<slot>|scalar <name> <v>|pick-texture <param>|game on|off`, `sound select a b|edit|trim|fade-in s|gain
dB|play|apply`, `anim play|seek s`, `assembly …` (the steps are listed in [Assembly](assembly.md)); probes `game-<n>` (welcome), `task-*` (start page), `champ-<name>`, `skin-<n>`, `dev-<n>` and `file-<n>` (Champions), `build`, `cook-server`; Share: `share-tab-changes|history|questions`, `diff-<n>`, `diff-undo-<n>`, `diff-take-<n>`, `diff-open-<n>`, `undo-all`, `commit-<n>`, `incoming-<n>`, `go-back`, `undo-version`, `version-did|back`, `mine-<n>`, `theirs-<n>`, `questions-use`, `stop-merge`; `items open <name>`, `cooker refresh|build|check-server|side <side>|auto|ai <how>|off|dump|preview <n>|name <text>|tab files|details|publish`,
`twrk-save <path>`, `twrk-open <path>`, `project new <folder> <name>|open <file>|close|save|convert|share <address>|clone
<address>|<folder>|identity <name>|icon <file>|sync [message]|commit [message]|answer mine|theirs|stop|focus|state` (`state` prints
a JSON line before `ok`; `busy` is null once git is done; use a local bare repository as the server and an own `HOME`),
`assembly skins|export-mod`, `wizard open <kind>|next|back|file <path>|query <text>|pick <n>|name
<text>|close`, `audio <pck name>|champion <name>|item <name>|mode files|champions|items|event <name>|edit <k>`
(`sound …` steps then drive the Wwise editor), `anim notify-move <k> <s>|notify-copy <k>|notify-remove
<k>|retime <s>`, `assembly mark <i>`, `meshgrid`, `meshskel`, `dialog close`); `shot <name>` lines
are taken by the script with `screencapture -l` on the app's window only (`scripts/winid.swift`).
Never save into the game folder from a test run.

`studio_state.assembly` is the Assembly view's `state_json` (file, path, table, row, column, total,
marks, columns, what is edited, unsaved files, undo labels). `studio_state.material` says whether the
material preview is drawn with game shaders (pair, animated, missing textures, or `gameError`);
`studio_state.meshGame` counts the mesh sections drawn with them and why the others are not;
`studio_state.meshPreview` lists the slots previewed with another material. `studio_state.audio` is the
Audio view: list mode, what is open and its files, events and sounds as shown, the Wwise editor. The wizard has `wizard range <a> <b>`
and `wizard dump` (step, rows found, a skin's parts, slots, picture, next ids, what was made). A sweep is the cheapest crash hunt: open
every map (`map open`, collision, nav mesh, Kismet) and select objects of every class of many
packages through MCP (`studio_open_package`, `studio_select`), in a debug build (overflow checks) and
a release build (wgpu validation differs).
