# Native Studio: mods and workspaces

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Mod cooker

Mod view (`cooker.rs`, `account.rs`, `modmeta.rs`), laid out like the website's mod page: a header
with the mod's icon (initials on a tone when it has none), name and facts, Name this mod… (an
unnamed mod), Remove from game (shown once `mod list --json` finds the mod installed here; also in
⋯; `mod remove` by the installed name; the installed Launcher's `tempest` lists, installs and removes,
`games::launcher_cli`, so the mods stay in the format it knows, and the Studio's own only without one), Play in Tempest Launcher (`tempest://`: the Launcher owns
launching), ⋯ (Build only…, Check on a server, Install here anyway, Install elsewhere…, Save a copy…, Remove from game,
Publish…) and **Build & install** (a fast build, into a temporary folder for an unnamed mod, then
`mod install` into this game unless files saved in place would hide whether the mod works); tabs
Files (game files you changed, each named in words with its counts on its line: `mod.preview`
runs for the first 8 files after every refresh; What changed unfolds the list of changes under a
file and keeps it unfolded across refreshes; errors shown in the file's row; with two files or
more, a bar above them ticks or unticks every file and removes the unticked ones from the list or
project in one go (`remove_left_out`, after a confirm; a file with unsaved edits always stays
listed, so it is neither counted nor offered in its ⋯ menu); other files),
**Upgrade a mod to deltas…** (`Cmd::UpgradeMod`, Package menu, palette, the Mod view's ⋯ menu;
`Studio::upgrade_mod` → `upgrade_mod_to`, driver `upgrade <mod>|<out.tempest>`,
`studio_state.lastUpgrade`): picks a mod and where the new package goes, runs `mod.upgrade` into a
temporary folder, packs it with `tempest mod pack` and signs it when the signing key exists,
like a build; the toast gives the sizes, kept files come as warnings with their reason,
Details (name, version, author, icon, readme; Advanced: id, dependencies, incompatible mods, who installs it, deprecation, Build only's compression)
and Publish (listing, game patches, changelog, a pointer to the website for images and visibility,
where the game patches are picked like on the website's upload form: Every patch (from the first
known patch, no end), A range (two clicks on the timeline; Also future patches leaves the end open)
or Specific (clicks pick and unpick), on a timeline of every patch in the Launcher's
`src/lib/data/versions.json` (read at build time, the "Unreleased" entry left out), saved as
`patches`/`patchFrom`/`patchTo` and sent as `--patch`/`--from`/`--to`;
signing and account); a right column on every tab with the mod card as the mod list shows it,
Publish… (Publish tab), the problems with a way to each fix, and the last build with its log.
**On a server** (`cooker/server.rs`, right column): where the mod is installed and why. Automatic
unless a side is picked under Details ▸ Advanced (`Meta::side` empty): `side_of` says `both` for game
data, server scripts, maps and new packages a server keeps, else `client` (left out of the manifest).
**Check on a server** (`Cmd::CheckOnServer`, also in ⋯ and the Mod menu) builds the mod into a
temporary package (`Purpose::Check`; the last build stays) and runs `tempest server check-mods` on
the game folder: what is stripped, what only players load, files and mods that are missing. It needs
no server and changes nothing.
Underneath: `mod.changes` per game file (re-read whenever `backend::EDITS` moves), source and delta/whole choice, `mod.preview`, a `…` menu per file (show the
changes, leave out, whole file, Discard my edits, Forget the copy, remove from the list or project:
`dismissed` by modified time), Other files (Add files…: Lua → `scripts/`, DLLs → `dlls/64/`,
`.upk`/`.dat`/`.pck` matched with `mod.match` + `mod.addCopy`, else shipped as a new file), Details
(name, id, version with a `to_semver` fix button, author and link), Listing (summary ≤ 140, tags,
source link, generative AI: whether it was used and how, where a box never ticked leaves what the
mod's page says and one unticked again takes it back; dependencies checked by `dependency_problem`;
`tempest-scripting>=1.0.0` added when Lua ships), icon (PNG ≤ 1 MB) and readme; the checks of the
Electron `modmeta.ts`, unit-tested, block Build (code without a signing key too). Build (`mod.cook`
with icon/authors/deps/extras + `tempest mod pack/sign`; in a project into `builds/`, asking before replacing a version),
Install, Save a copy, **Publish…** (`mod publish --json` with patches/range/changelog/listing,
outcome parsed, an auth error asks for an API key in place and publishes again), **Signing and
publishing** (key fingerprint from `mod fingerprint`, Create my signing key = `mod gen-key --id`,
Prove it is my key = `mod sign-text`, API key log in/replace/forget = `mod login`, read from
`repo.json`). The details live in the project file (`Project.cooker`) or per game folder. Driver:
`cooker build` and `cooker publish-dialog` (never publish from a test).

## Workspace files

Workspace files (`workspace.rs`: `twrk.save` linked/portable, `twrk.read`/`twrk.apply`, a `.twrk`
argument opens one).

## Mod projects

**Mod projects** (`project.rs`): New/Open/Close project, a folder with `project.json` and `edits/` (one file per edited
object, row or sound: [backend](../../Tempest.UnrealScript/docs/backend.md)), `mod-files/`, `assets/`, `builds/`,
`README.txt`; it saves itself 1.5 s after the last edit (`backend::EDITS` counts successful mutating calls, not
`project.*`), ⌘S saves the project and Write into the game folder is its own command, the header shows the project chip
(save state, menu) and Build & install; closing saves or discards, then unloads the edits (`package.discard`, `mcts.discard`);
the cooker lists only the project's files (plus unsaved ones), takes its details, ships `mod-files/` as an extra and builds
into `builds/`. Older projects are one linked `<id>.twrk` (`state.project` holds the details); they still open and save, and
a banner, the chip's menu and Share offer to convert them (`Cmd::ConvertProject`, `project.convert`; the old file stays as
`.twrk.bak`; Studios before 1.0.0-alpha.25 cannot open a folder).

**Outside changes and questions** (`project_folder.rs`): each save also loads what changed in the folder, and
`project.status` is asked when the window becomes active. What both sides changed and could not be combined is in
`shared.conflicts`: a banner and the Share page's **Choose what to keep** tab (`render_questions`: both values side by
side, `shared.answers`; a thing taken whole lists every field with `sides`, and both pictures); the mod does not close, and the Studio does not quit or restart, until
they are answered. Files that could not be used are in `shared.problems` and never written. The mod page's files
outside the project count only when chosen on this computer (`prefs.outside_files`): details come from others.

**Git** (`src/git.rs` runs the installed git and knows nothing of the UI; `project_git.rs`): Share (an empty repository's
address), Open a mod from git, Sync (save → commit → fetch → merge → questions → load → push), commit only. Rules:
only the project's folder is committed; no force push, `reset --hard`, `clean` or `stash`; git runs only in repositories
the Studio made or cloned or the person allowed (`prefs.git_trusted`); no password is asked for, kept or shown; name and
email are set per repository. While `shared.busy` is set, git has the files and nothing is saved. A merge waiting for answers
stays in the repository, so it survives a restart. `claim_ids` gives each person a block of new ids in `project.json`.

**Versions** (`versions.rs`, drawn by `share.rs`): the Share page of a mod in a repository. *Your changes* compares the
folder with `HEAD`, *History* lists commits (and what is on the server but not here), a version shows what it changed or
what going back would change; `project.diff` puts files in words. Undo a change, take one thing as it was then, go back
to a version (the files of then as a **new** commit, everything since stays) and undo only one version (a three-way
`project.merge` against its parent, asking when later edits touch the same). What is replaced is kept in
`.studio/replaced/`; id ranges (`keep_ranges`) survive going back. `shared.versions.stamp` says when to read again.

Mod view build options: **Compression** (smallest file = LZMA, faster build = zstd; `mod.cook
{compression}`, kept with the mod's details), **Add folder…** (shipped under its name), **Install
into this game** (asks first when files of the mod were saved in place here) and **Install
elsewhere…** (another copy of the game). Workspace files keep the id range for new assembly content
(`idRange`).
