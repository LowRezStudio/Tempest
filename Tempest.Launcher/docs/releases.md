# Launcher releases and CI

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Release / CI

`.github/workflows/release.yml` runs on `v*` tags and on manual dispatch. A tag gets one draft
release — title `Tempest Launcher <tag>`, body the annotated tag's message plus the code-signing
policy link — that the platform builds attach to. A dispatch creates no release and only leaves the
files on the workflow run.

| runner | files |
| --- | --- |
| `windows-latest` (x64) | `Tempest-Launcher-Setup-<version>.exe` (NSIS), its `.blockmap`, `latest.yml` |
| `macos-15` (arm64) | `Tempest-Launcher-<version>-arm64.dmg`, its `.blockmap`, `latest-mac.yml` |
| `ubuntu-22.04` (x64) | `Tempest-Launcher-<version>.AppImage`, the deb and rpm, `latest-linux.yml` |

The deb and rpm are named after `electron/package.json`'s `name`, not the product name:
`tempest-launcher-electron_<version>_amd64.deb` and
`tempest-launcher-electron-<version>.x86_64.rpm`.

- Toolchain: .NET 10, Node 22, pnpm, Rust (the `upk` sidecar) and Zig via `setup-anyzig`; the
  workflow pins no Zig version, `Tempest.Utils/build.zig.zon` carries the minimum.
- Only the launcher's dependency graph is installed:
  `pnpm --filter tempest.launcher --filter tempest-launcher-electron install --frozen-lockfile`. The
  root package is installed either way, so `prepare` (husky) runs.
- `electron-builder` runs with `--publish always` on tags, which is how its files reach the draft the
  `release` job made, and `--publish never` on dispatch.
- The bundled CLI sidecar comes from `scripts/build-cli.js`: the AOT `tempest` CLI, `upk` and the
  faststart DLL, built concurrently inside that one step and copied to
  `electron/resources/binaries`, which `electron-builder.yml` ships as the app's `resources/binaries`
  next to the exe. The launcher and the CLI look for `upk` and the SQLite library there.

The CLI also ships on its own, as `Tempest-CLI-<version>-<os>-<arch>.zip` holding just those
binaries, so the CLI and mod tooling run without the launcher. That is `.github/workflows/cli.yml`
on `cli-v*` tags — separate draft releases, never marked latest, and unsigned (SignPath covers the
launcher and the Studio native bundle only). Their tag must match the version in
`Tempest.Launcher/package.json`, which the workflow checks first.

## Updates

The launcher updates itself with `electron-updater` (`electron/src/updater.ts`; it never downloads
on its own), reading the `latest*.yml` published beside the installers. Drafts are ignored, so
publishing the draft is what makes an update available. On Linux the updater can only apply an
update to an AppImage or to a deb/rpm it can reinstall with its package manager; any other install
(an AUR repackage, an unpacked build) is updated through whatever installed it.

The v1.0.3 Tauri installs never read those files: they poll `latest.json` on `releases/latest`.
The `tauri-manifest` job therefore signs the Windows NSIS installer with the old Tauri updater key
(`TAURI_SIGNING_PRIVATE_KEY`, its password) and writes a `latest.json` for `windows-x86_64` and
`windows-x86_64-msi`, both pointing at that same installer. The new launcher then offers once to
remove the leftover Tauri MSI (`electron/src/legacy.ts`). Keep that job, and keep `releases/latest` a
launcher release, while v1.0.3 installs exist.

## Windows code signing (SignPath)

Signing is on when the repository has the variables `SIGNPATH_ORGANIZATION_ID`,
`SIGNPATH_PROJECT_SLUG` and `SIGNPATH_SIGNING_POLICY_SLUG` and the secret `SIGNPATH_API_TOKEN`;
without them the Windows build is unsigned and electron-builder publishes it as before.

SignPath signs files the workflow uploads as GitHub artifacts (its action,
`signpath/github-action-submit-signing-request`, lets it verify they come from this repository's
build), so electron-builder cannot sign during its build. The Windows job runs
`electron-builder --dir`, has `Tempest Launcher.exe` and our own `resources/binaries` files
(`tempest.exe`, `upk.exe`, the faststart DLL; not SQLite's `e_sqlite3.dll`) signed (`launcher-app`),
builds the NSIS installer from them with `--prepackaged`, has it signed (`launcher-installer`), then
`electron/scripts/refresh-update-info.js` rebuilds `latest.yml` and the blockmap for the signed
installer — its bytes changed, and electron-updater rejects a download that does not match them —
and the job attaches the three files to the draft release itself. Each request waits for an approver
in SignPath.

The artifact configurations are kept in `.signpath/artifact-configurations/`; SignPath does not read
them from the repository, paste a changed one into the project there. They require every signed
file's product name and version (the launcher's, parameter `version`): `build-cli.js` passes it to
the CLI (`-p:Version`), upk (`TEMPEST_VERSION`, `crates/tempest-assets/build.rs`) and faststart
(`-Dversion`, `Tempest.Utils/build.zig`). The terms of the SignPath Foundation certificate
(https://signpath.org/terms) also want the README's "Code signing policy" kept current and a link to
it on every release page, which the release job adds under the tag notes.

## Releasing

Run `just bump` (or `pnpm bump` from `Tempest.Launcher/`; the script's `git add -A` commits the
whole tree):

1. Prompts for the new version, suggesting the next pre-release number when the current one ends in
   `-<number>`
2. Prompts for patch notes (a single line)
3. Writes the version to `package.json` and `electron/package.json`
4. Commits `chore: bump to v<version>` with the notes in the body
5. Creates the annotated tag `v<version>` with the notes as its annotation
6. Offers to push the commit and the tag; `git push && git push origin v<version>` otherwise

Pushing the tag starts the release. The `release` job extracts the tag annotation and appends the
code-signing policy link; the platform jobs then fill the draft, which stays a draft until someone
publishes it on GitHub. Publishing is also what hands the update to installed launchers.

## Local release builds

From `Tempest.Launcher/electron`, `node scripts/build.js` (or `pnpm build`, or `just launcher-build`
from the repository root) runs `build-cli.js`, compiles the host, builds the frontend and finishes
with `electron-builder`, writing to `Tempest.Launcher/dist`. It needs the same toolchain as CI: .NET
10, Zig, Rust and the platform's packaging tools. Sidecar binaries land in
`electron/resources/binaries`, already installed by that script. Add `--publish never` to the
`electron-builder` call before running it on a tagged commit with `GH_TOKEN` set, or it will attach
the local build to that tag's draft.
