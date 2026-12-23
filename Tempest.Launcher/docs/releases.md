# Launcher releases and CI

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Release / CI

| workflow | runs on | does |
| --- | --- | --- |
| `release.yml` | `v*` tags, by hand | build, sign, draft release |
| `launcher-ci.yml` | pushes to master and pull requests that touch the launcher, twice a week, by hand | checks and tests, and the same build |
| `launcher-build.yml` | called by those two | unsigned packages for every platform, as artifacts of the run |

A release goes through four jobs:

1. **plan** reads the version, stops if the tag is for another one or is already published, and
   chooses the signature.
2. **build** makes the packages. It cannot write to the repository.
3. **sign** has the Windows files signed; skipped when signing is off.
4. **publish** checks the files, writes `latest.json` and attaches everything to one draft release:
   title `Tempest Launcher <tag>`, body the annotated tag's message plus the code-signing policy
   link. A draft is therefore complete or not there. If a platform fails, re-run the failed jobs.

Started by hand on a branch, it does all of that except the draft release: a full rehearsal, signing
included. Started by hand on a tag that is not published yet, it makes the draft again.

| runner | files |
| --- | --- |
| `windows-latest` (x64) | `Tempest-Launcher-Setup-<version>.exe` (NSIS), its `.blockmap`, `latest.yml` |
| `ubuntu-22.04` (x64) | `Tempest-Launcher-<version>.AppImage`, the deb and rpm, `latest-linux.yml` |

There are no macOS releases for now, of the launcher or of Studio Native: GitHub is too often out of
Macs, and one missing build holds up the whole release. To bring them back, put the line their build
matrix has in a comment (`launcher-build.yml`, `studio-native-release.yml`) back into it. Installed Mac
launchers find no `latest-mac.yml` in a release without one, so they stay on the version they have.

The deb and rpm are named after `electron/package.json`'s `name`, not the product name:
`tempest-launcher-electron_<version>_amd64.deb` and
`tempest-launcher-electron-<version>.x86_64.rpm`.

- `electron/scripts/build.js` is the whole build, in CI as well as locally. It never publishes.
- `electron/scripts/check-packages.js` ends it, and runs again after signing and before publishing. It
  fails when the app has no `app-update.yml` (the Windows v1.6.7 and v1.6.8 could not find updates
  because of that) or a file does not match its `latest*.yml`.
- The bundled CLI sidecar comes from `scripts/build-cli.js`: the AOT `tempest` CLI, `upk` and the
  faststart DLL, copied to `electron/resources/binaries`, which `electron-builder.yml` ships as the
  app's `resources/binaries` next to the exe. The launcher and the CLI look for `upk` and the SQLite
  library there.

### What CI keeps between builds

`upk` takes most of a cold build and rarely changes. `scripts/native-tools.js` builds it with the
faststart DLL and the Wine injectors, and the `native-tools` action caches the result under a hash of
their sources. They hold no version, or every release would compile them again:
`scripts/stamp-version.js` writes it into the Windows files afterwards. `TEMPEST_NATIVE_DIR` makes
`build-cli.js` take them from a folder.

Only `launcher-ci.yml` on master saves that cache: GitHub lets a tag read master's caches but never
another tag's. A release tagged before CI has built a change to those sources compiles them itself.
npm packages, NuGet packages and Electron are not cached, since downloading them takes a few seconds.

The CLI also ships on its own, as `Tempest-CLI-<version>-<os>-<arch>.zip` holding just those
binaries, so the CLI and mod tooling run without the launcher. It is attached to the launcher
release, so the CLI and the launcher share one version and one tag. The zip is unsigned (SignPath
covers the launcher and the Studio native bundle only).

## Updates

The launcher updates itself with `electron-updater` (`electron/src/updater.ts`; it never downloads
on its own), reading the `latest*.yml` published beside the installers. Drafts are ignored, so
publishing the draft is what makes an update available. On Linux the updater can only apply an
update to an AppImage or to a deb/rpm it can reinstall with its package manager; any other install
(an AUR repackage, an unpacked build) is updated through whatever installed it.

The v1.0.3 Tauri installs never read those files: they poll `latest.json` on `releases/latest`.
The `publish` job therefore signs the Windows NSIS installer with the old Tauri updater key
(`TAURI_SIGNING_PRIVATE_KEY`, its password) and writes a `latest.json` for `windows-x86_64` and
`windows-x86_64-msi`, both pointing at that same installer. The new launcher then offers once to
remove the leftover Tauri MSI (`electron/src/legacy.ts`). Keep that step, and keep `releases/latest` a
launcher release, while v1.0.3 installs exist.

## Windows code signing (SignPath)

Signing is a job of its own, with one switch for the launcher and Studio Native:

| choice | certificate |
| --- | --- |
| `none` | unsigned; what an unset `WINDOWS_SIGNING` means |
| `test` | SignPath's test certificate (policy `test-signing`). Windows does not trust it: only to try the pipeline, never for a published release |
| `release` | the SignPath Foundation certificate (policy `release-signing`) |

- For every release: `gh variable set WINDOWS_SIGNING --body release`
- For one run: `gh workflow run release.yml --ref <branch or tag> -f signing=test`

Both need the repository variables `SIGNPATH_ORGANIZATION_ID` and `SIGNPATH_PROJECT_SLUG` and the
secret `SIGNPATH_API_TOKEN`; having those set does not turn signing on.

SignPath signs files the workflow uploads as GitHub artifacts, which lets it verify they come from
this repository's build. The `sign` job takes the unpacked app from the build, has
`Tempest Launcher.exe` and our own `resources/binaries` files (`tempest.exe`, `upk.exe`, the faststart
DLL; not SQLite's `e_sqlite3.dll`) signed (`launcher-app`), builds the NSIS installer from them with
`--prepackaged` and has it signed (`launcher-installer`). `electron/scripts/refresh-update-info.js`
then rebuilds `latest.yml` and the blockmap for the signed installer: its bytes changed, and
electron-updater rejects a download that does not match them. Each request waits up to an hour for an
approver in SignPath.

The artifact configurations are kept in `.signpath/artifact-configurations/`; SignPath does not read
them from the repository, paste a changed one into the project there. They require every signed
file's product name and version (the launcher's, parameter `version`): `build-cli.js` passes it to
the CLI (`-p:Version`) and stamps it on upk and faststart. The terms of the SignPath Foundation certificate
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

Pushing the tag starts the release, which stays a draft until someone publishes it on GitHub. Publishing is also what hands the update to installed launchers.

## Local release builds

From `Tempest.Launcher/electron`, `node scripts/build.js` (or `pnpm build`, or `just launcher-build`
from the repository root) runs `build-cli.js`, compiles the host, builds the frontend and finishes
with `electron-builder`, writing to `Tempest.Launcher/dist`. It needs the same toolchain as CI: .NET
10, Zig, Rust and the platform's packaging tools. Sidecar binaries land in
`electron/resources/binaries`, already installed by that script.
