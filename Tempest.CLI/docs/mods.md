# Mod deltas, signing and trust

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Loaders: V2 and V3

A `.tempest` mod is loaded in one of two ways (`ModRecord.Loader`; package formats 1 to 3 below are
something else):

- **V2** writes mods into the game folder, with backups in `.tempest/v2/`. They load however the game is
  started.
- **V3** leaves the game folder alone. Mods are in a shared store (`Mods/ModStore.cs`, `<app
  data>/com.lowrezstudio.tempest/mods/<id>/<hash>`, `TEMPEST_MOD_STORE` overrides it, counted in
  `refs.json`). `Mods/V3Resolver.cs` writes `.tempest/v3/plan.json` and runs `upk v3 resolve`
  (`tempest-assets/src/v3.rs`), which builds merged files into the shared cache next to the store and
  lists every redirected file in `.tempest/v3/manifest.json`. The injected
  [modloader](../../Tempest.Utils/docs/modloader.md) reads that list, so mods load only when Tempest
  starts the game.

`ModCommands.InstallsAsV3` chooses: `--loader v2|v3`, else V2 when the instance has V2 mods, else V3 (V2
on a clean instance whose Tempest has no modloader DLL). `tempest mod migrate <game>` moves an instance to
V3 (`ModV3Migrator`: imports the mods, restores the game's files, adopts deltas that are already built) and
`--to v2` moves it back (`ModV3Downgrader`). The way back refuses, before it changes anything, JSON patches
and mods that change the same thing; a later failure puts every file back.

V3 mods have an order (`LoadOrder`, 0 is the top of the list and wins; `tempest mod reorder`). On a
conflict `--priority above|below` keeps both mods. Besides deltas and whole files, V3 merges INI and
localization files and JSON patches (`.jsonpatch`, `deltas/<path>.json`).

`mod v3-status`, `mod v3-resolve` and `mod store-prune` report, rebuild and clean up.

**Several instances of one game folder** (`Mods/GameInstances.cs`): the first keeps its mods in the game
folder's `.tempest`. `tempest instance add <game> [--empty]` makes another one in
`<game>/.tempest/instances/<id>`, with a `.tempest` of its own (`mods.json`, `mods.lock`, `v3/`), and
prints that path; every command takes it as the instance's path. `GameInstances.ModsRoot` gives the folder
with the instance's mods, `GameFolderResolver.Resolve` the game folder. They all load by V3 only, because
V2 changes files they share: V2 and V1 installs, `migrate --to v2` and `instance add` next to such mods are
refused. The manifest of an added instance also redirects `.tempest/mods/mods.json` to its own, which is
where Tempest Scripting looks for its mods. Mod settings (`ChaosGame/Config/mods/`) and trusted keys belong
to the game folder, so all its instances use the same.

More than one Tempest can change a game's mods: the launcher's, a standalone CLI, the one in the Studio.
One that does not know a field of `mods.json` drops it when it saves. Raise
`ModRecord.CurrentMetadataVersion` when that would break mods: a CLI with a lower one only lists them
(`ModLock` throws `NewerModFormatException`). CLIs from before 1.8.2 do not check. Those from before V3
turned every V3 mod into a V2 one without files; migrating finds them in the store again
(`ModStore.FindLostAsync`), but their order is lost.

## Mod deltas

This section describes V2, where the game file itself is rebuilt. V3 applies the same deltas into its
cache, on top of the game's untouched file.

A `.tempest` package changes a game file either whole (`files/<game path>`, replaces the file; two
mods on one file conflict) or by **delta** (`deltas/<game path>.tdelta`: only the objects or rows
the mod added, changed or removed, keyed by object path / table id column, never by index). Deltas
of several mods on one file compose; conflicts are per object (`ModV2Installer` compares the keys of
the delta files, `DeltaResolver.Keys`). Objects of a package both change are then checked with `upk
delta check <pristine> <installed> <new>` (`DeltaResolver.ConflictsAsync`): a movie both change is
merged tag by tag and changes to different properties of one object compose, so only what really
overlaps prompts: the new mod replaces the ones it conflicts with, or the install is cancelled
(installing both with the later one winning, "stack", was removed in December 2026; mods stacked
before still apply in install order). The game file is derived:
`Tempest.CLI/Mods/DeltaResolver.cs` rebuilds it as *base + every enabled mod's delta in install
order* with the `upk` sidecar (one `upk delta batch` run for every file to rebuild, so the class
database loads once; found next to the `tempest` CLI, `TEMPEST_UPK`, or the repo's
`Tempest.UnrealScript/target/release/upk` in dev) after every install, remove, enable and disable,
and at launch, printing `[progress] 42% <what>` lines on stderr while it works (the launcher's mod
rows show them as "Patching game files 42%", streamed through `shell:execute`'s `streamId`); the
base is the pristine file kept as the `.tempest/v2/backup/` copy (made when a delta first touches
the file), or the copy of the one mod that replaces the file whole. `.tempest/v2/deltas.json`
records the stack and output hash per file, with each input's and the output's size and write time,
so an unchanged stack costs no hashing (a file whose size or write time changed is hashed again); when no delta is
left the backup is restored. The backup is shared: a whole-file mod makes the same copy when it
first replaces the file, so it stays while any installed mod needs it (a mod that owns the file,
enabled or not, or an enabled one patching it; `DeltaResolver.BackupStillNeeded`, `OwnedByAnother`),
and a file without a backup is deleted with its mod only when it is the mod's own copy or a build
of it (`ModV2Installer.IsModsOwnFile`), never when it is the game's. `ModRecord.DeltaFiles` lists the targets (counted as owners by
`ModIntegrity`, so the game copy is not compared to a snapshot, and hashed by `PackageHashes` like
owned files). A `set` whose base object no longer matches (another mod changed it first) is applied
anyway and reported as drift (`[deltas] note:` on stderr). Deltas are as small as the change: an
object whose change is only in its tagged properties ships just those properties (a `patch` op,
merged into the object as it is at apply time, so two mods changing different properties of one
object compose); a large payload is stored compressed against the base object's bytes (zstd with the
base as dictionary, a `from` op, used when clearly smaller; it needs that original object, which the
resolver's pristine backup provides, and is skipped with a warning when the game file differs); the
mini package and object files are LZMA-compressed. Large objects (payloads of 16 KiB or more) can be
**shared object files** instead (delta version 2): `shared/<sha256>.tobj` at the mod root, a
one-export package whose bytes depend on the object only, so an object a mod changes the same way in
several packages (Maeve's mesh in her `_SF` package and a device's) ships once and every delta
refers to it by hash; the Studio's cooker finds (uncompressed) which large objects two or more of
the mod's files contain and shares exactly those (sharing every large object made mods bigger:
objects compress better next to the objects like them); package diffs run on every core (`mod_items`
→ `package_item`), every compression job of every delta and object file goes through one pool
(`pack_all`: biggest first, within a 6 GiB encoder-memory budget), finished items are cached per
source/target/backup stamp and sharing set for the session (`cook_cache`, `holds_cache`,
`packed_cache`: a rebuild with nothing changed takes under a second); `mod.preview` never
compresses, runs its diffs in parallel and is cached the same way. Cassie Bow (5 packages, 230 MB):
61 MB in about 25 s. The Build card's **Compression** choice (`meta.compression`, `mod.cook
{compression}`): "Smallest file" (LZMA, default) or "Faster build" (zstd 12: Cassie Bow 79 MB in
about 9 s); readers detect either by its magic, `upk delta create --shared <dir>` on the CLI. The
launcher stores `shared/` in the installed mod's folder like any other entry and `upk` finds it
above the delta (`Delta::read`); `DeltaResolver.ReadHeader` accepts versions 1 to 4; deltas are
version 2 whenever they are compressed (almost always), version 3 when a property patch is
compressed against the base object (changed movies), and version 4 when they carry a shader cache
(a level or package whose compiled shaders changed), so mods made now need an up-to-date
launcher. Format, `upk delta create|apply|info|digest|verify` and the Studio's base records:
[backend delta reference](../../Tempest.UnrealScript/docs/deltas.md). Signing is unchanged: deltas
are ordinary entries in `CHECKSUMS`, and the code policy below does not treat script packages as
code.

**Upgrading a mod** (`tempest mod upgrade <mod> --game <folder> [--output <file>] [--key <file>]
[--fast] [--json]`): rewrites a mod so every game file it changes ships as a delta of today's format.
The input is a `.tempest` or `.zip` package, a mod folder, or a bare `.upk` / `.pck` / `.dat` of the
first mod format (a manifest is made from its name). `upk mod upgrade` does the work (`mod.upgrade`
in the [backend](../../Tempest.UnrealScript/docs/deltas.md)): whole files under `files/` and deltas
of older builders are made again against the game at `--game` (its pristine file: the launcher's
backup when a mod changed it), each new delta is rebuilt and compared with the mod's file, and the
mod's own entry is kept when that fails or when the delta is not smaller zipped (files `upk` cannot
read, or a delta bigger than the file); a file the same as the game's is left out; code, scripts,
readme, icon and new files are carried over. The CLI packs the result like `mod pack`, next to the
mod as `<name>-upgraded.tempest` by default, and signs it with `--key` (the author's signature does
not cover the new contents: an upgraded package with DLLs or Lua needs signing again to install).
Clean HUD 7.5 MB → 0.94 MB, Golden Seris 38 MB → 2.2 MB, both install to byte-identical game files.

## Mod format 3: build information

Format 1 is a bare game file, format 2 a `.tempest` package; format 3 is a package whose
`manifest.toml` has a `[build]` table (`Mods/ModBuild.cs`). The tool that made the mod folder writes
`format = 3`, `tool` and `tool_version`: the Studio's cooker (`mod.cook {tool, toolVersion}`,
`tempest-studio`), `mod upgrade` (`tempest-upgrade`, with `upgraded_from`: the old tool, or `format
1` / `format 2`; `upgrade::stamp_upgrade` in Rust, the CLI sets it again when it packs), the
launcher's converter (`tempest-launcher`, `packaging.ts`). `tempest mod pack` (and so every Studio
build) rewrites the table in the package, never in the folder: the declared tool kept (`unknown`
when none: packed by hand), plus `packed_by`, `deltas`, `whole_files` (`files/` entries of a kind
deltas exist for: `.upk .u .umap .pck .dat`), `delta_version`, `compression` (`lzma`, `zstd`,
`mixed`, `none`, from the magic of every delta's mini package and shared object) and
`shared_objects`. Older launchers ignore the table.

Readers never trust the declared facts: `ModBuild.Inspect` derives them from the files again, and
`ModBuild.Check(game)` calls a mod **outdated** when it is format 1 or 2, or when it replaces game
files whole (only files the given game folder has count, so new packages are fine; `mod upgrade`
output is exempt, since it keeps a file whole only when no delta works or is smaller). `tempest mod
check <pkg|folder> [--game <dir>] [--json]` prints this (exit 0 current, 1 outdated, 2 error), for
authors and the team. Only the mod repository enforces the format (mods.lowrezstudio.com: outdated
uploads are refused, from its own reading of the package since it has no game; on 2027-01-11 the
team upgrades or hides what is still listed). Installs never check it: a local file installs
whatever its format.

## Side, incompatible mods and deprecation

Three optional keys of `[mod]`. They did not raise the mod format: an older Tempest ignores them.

```toml
[mod]
side = "both"
incompatible = ["old-hud", "some-lib<2.0.0"]
deprecated = { replacement = "new-hud", reason = "Merged into New HUD" }
```

| Key | Meaning |
| --- | --- |
| `side` | Where the mod has to be installed: `client`, `server` or `both`. Without it, a mod is a client mod. A server asks its players for its `both` mods. |
| `incompatible` | Mods that cannot be enabled together with this one, written like `dependencies`. One of the two mods naming the other is enough. |
| `deprecated` | The mod should no longer be used. `replacement` is the id of the mod to use instead and `reason` is shown to players; both can be left out (`deprecated = true`). |

Installing a mod that is incompatible with an enabled one stops with a conflict, like two mods that
change the same file, and `--replace` removes the other mod. `mod enable` refuses.

## Mods on a server

`tempest server build-mods <server> <out-dir> --mods a.tempest,b.tempest` makes a copy of a server
folder with mods installed. The server folder is only read, so matches running from it go on.
`--json` prints what was installed and which DLLs to load; the same report is written to
`server-mods.json` as the last step, so a folder without it is an unfinished build.

- Files of 64 KB and more that no mod changes are hard links, except INI files. Put the copy on the
  same disk as the server folder, or they are copied.
- Changes to files only a client loads (menus, lobby models, sounds, textures) are left out and listed
  in the report. Packages the mods change are stripped again afterwards.
- Mods are installed in the given order, with the ones a mod depends on before it. A missing
  dependency or two incompatible mods fail the build.
- DLL and Lua mods need a signature by a trusted key, and there is no option to allow others.

`tempest server check-mods <game> --mods a.tempest --json` tells a mod's author what a server would
make of it, without a server: the same installation and stripping, in a temporary folder with only
the game's own copies of the files the mods change. The report adds each package's size before and
after (`files`), and lists missing files (`missing`) and mods (`needs`) instead of failing.

## Mod signing

`.tempest` packages carry `CHECKSUMS` (sha256 per file), `CHECKSUMS.asc` (OpenPGP signature over it)
and `SIGNER.pub` (the signer's public key, listed in CHECKSUMS). `tempest mod install` policy
(`Tempest.CLI/Mods/ModV2Installer.cs`): a package with code (any PE image, or `.lua` other than
`.d.lua` stubs) installs when signed by a trusted key, needs `--allow-untrusted` when validly signed
by an unknown key (the launcher's `UnverifiedModDialog`: for packages from the mod repository,
`fromRepository` through `installModFile` / the install queue, it says the code was reviewed by
moderators but the signer is not vetted and a review can miss things; for local files it keeps the
stronger "Untrusted Code Warning"), and is refused when unsigned, invalidly signed or signed by a
revoked key. Packages without code install regardless. Packages may not write into
`<game>/.tempest/` or outside the game/mod folder. Entry paths are matched to the game folder's
casing before anything is written (`Mods/GamePath.cs`: `files/…` and `deltas/<game path>.tdelta`
entries, and the v1 installer's file name), so a mod naming
`chaosgame/cookedpcconsole/maeve_assets_sf.upk` replaces the game's `MAEVE_ASSETS_SF.upk` on
case-sensitive file systems (Linux) instead of creating a second file; parts that do not exist keep
the mod's spelling. Checksums and the code check still use the names as stored. `mods.json` records
`OwnedFiles` / `DeltaFiles` as full paths; `ModCommands.LoadMetadata` reads them back under the name
the game folder was opened by, following symlinks (`GamePath.Real`), so an instance added as
`~/.steam/root/…` and one added as `~/.local/share/Steam/…` see the same records. A delta target
that is still outside the game folder is refused by the resolver.

Trust (`Tempest.CLI/Mods/TrustStore.cs`): `keys/trusted.keys` (armored public keys) and
`keys/untrusted.keys` (fingerprints / long key IDs) are compiled into the CLI and published to
`https://cdn.lowrezstudio.com/keys/` (R2 bucket `lowrezstudio-cdn`, rclone remote `lowrezstudio`)
with `.asc` signatures by a list signer (Tom, Kyiro). Online: built-in + published trusted keys +
`*.pub` in `<game>/.tempest/keys/` and `<app data>/com.lowrezstudio.tempest/keys/`. Offline or
unverifiable lists: built-in keys only, plus the last verified untrusted list cached in `<app
data>/com.lowrezstudio.tempest/keys-cache/`. Revocations always win; at launch, enabled mods signed
by a revoked key are disabled, and DLLs of mods installed unsigned are not injected.
`TEMPEST_KEYS_URL` points the CLI at another URL or a local folder (testing). To trust or revoke a
key: edit `keys/*.keys`, then `just keys-publish`; no release needed.

The client refuses script packages (and the startup maps) whose SHA-1 differs from the table in its
executable (RCDATA 1010, "SHA Verification failed ... Bad hash"). At launch,
`Tempest.CLI/Launcher/PackageHashes.cs` writes the hash of every listed file an enabled mod replaced
into the started process, so mods can ship recompiled script packages, with or without DLLs injected.
Under Wine `inject32/64.exe --hashes` (`inject/hashes.zig`) does the writing inside the game's prefix,
and the CLI that launched the game follows `mods.json` to keep the hashes current while it runs. Only
files of enabled mods are covered: a modified file no enabled mod owns is still refused (unless
Tempest Scripting is loaded, whose `sha.rs` turns the check off altogether).

The private signing key lives at `$TEMPEST_SIGNING_KEY`, else `<app
data>/com.lowrezstudio.tempest/signing/tempest.key`; never commit it. CLI ↔ repository: `tempest mod
search`, `mod login <api key>`, `mod publish <pkg> --from <patch>`, `mod install <game>
<id>[@version]` talk to mods.lowrezstudio.com (`Tempest.CLI/Mods/ModRepoClient.cs`, config in `<app
data>/com.lowrezstudio.tempest/repo.json`, `TEMPEST_REPO_URL`/`TEMPEST_REPO_KEY` override). A mod made
with generative AI says so: `mod publish --ai-disclosure "<how it was used>"`; `--no-ai-disclosure`
takes it back, and an update with neither keeps what the mod says. Recipes:
`just mod-keygen`, `just mod-pack <dir> <out>`, `just mod-sign <pkg>...`, `just mod-sign-text
<text>` (detached signature over a text, used to verify a signing key on mods.lowrezstudio.com),
`just mod-verify <pkg>`, `just keys-sign`, `just keys-publish`, `just keys-status`; `just
scripting-build` signs its packages when the key exists.
