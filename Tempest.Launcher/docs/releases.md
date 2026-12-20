# Launcher releases and CI

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Release / CI

`.github/workflows/release.yml` builds on tags (`v*`) or manual dispatch:

- Windows → Electron NSIS installer
- macOS → Electron DMG
- Linux → Electron AppImage + deb + rpm
- Installs .NET 10, Zig 0.16.0, Node 22, pnpm
- Uses `pnpm install --frozen-lockfile` and `electron-builder` (`--publish always` on tags,
  `--publish never` on dispatch)
- Each app's workflow installs only its own dependency graph, not the other app's: `pnpm --filter
  tempest.launcher --filter tempest-launcher-electron install --frozen-lockfile` (the Studio's is
  the mirror image). The root project is installed either way, so `prepare` (husky) runs.
- Uploads artifacts and creates a draft GitHub release
- Release notes are pulled from the annotated tag's message (set by `pnpm bump`)
- The bundled CLI sidecar (`scripts/build-cli.js`: AOT `tempest` CLI, `upk` and the faststart DLL) is
  built by three independent jobs in parallel.
- Also publishes the CLI alone, as `Tempest-CLI-<version>-<os>-<arch>.zip`: the same
  `resources/binaries` directory the launcher carries (`tempest`, `upk`, faststart and the SQLite
  library it loads from its own directory), so the CLI and mod tooling run without the launcher.

## Windows code signing (SignPath)

Signing is on when the repository has the variables `SIGNPATH_ORGANIZATION_ID`,
`SIGNPATH_PROJECT_SLUG` and `SIGNPATH_SIGNING_POLICY_SLUG` and the secret `SIGNPATH_API_TOKEN`;
without them the Windows build is unsigned and published by electron-builder as before.

SignPath signs files the workflow uploads as GitHub artifacts (its action,
`signpath/github-action-submit-signing-request`, lets it verify they come from this repository's
build), so electron-builder cannot sign during its build. The Windows job runs
`electron-builder --dir`, has `Tempest Launcher.exe` and our own `resources/binaries` files
(`tempest.exe`, `upk.exe`, the faststart DLL; not SQLite's `e_sqlite3.dll`) signed (`launcher-app`),
builds the NSIS installer with `--prepackaged`, has it signed (`launcher-installer`), then
`electron/scripts/refresh-update-info.js` rebuilds `latest.yml` and the blockmap for the signed
installer and the job attaches the three files to the draft release itself. Each request waits for
an approver in SignPath.

The artifact configurations are kept in `.signpath/artifact-configurations/`; SignPath does not read
them from the repository, paste a changed one into the project there. They require every signed
file's product name and version (the launcher's, parameter `version`): `build-cli.js` passes it to
the CLI (`-p:Version`), upk (`TEMPEST_VERSION`, `crates/tempest-assets/build.rs`) and faststart
(`-Dversion`, `Tempest.Utils/build.zig`). The terms of the SignPath Foundation certificate
(https://signpath.org/terms) also want the README's "Code signing policy" kept current and a link to
it on every release page, which the release job adds under the tag notes.

## Releasing

Use the bump script from `Tempest.Launcher/`:

```bash
pnpm bump
```

It will:
1. Prompt for the new version (suggesting the next pre-release number)
2. Prompt for multi-line patch notes
3. Update `package.json` and `electron/package.json`
4. Commit with the patch notes in the body
5. Create an annotated tag with the patch notes
6. Prompt to push to origin

The CI workflow then extracts the tag annotation and sets it as the GitHub Release body.

For local release builds, match the CI environment and ensure the sidecar binaries exist.
