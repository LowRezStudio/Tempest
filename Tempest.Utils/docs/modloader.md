# modloader (Tempest V3)

[Agent entry point](../AGENTS.md). Source: [`src/modloader.zig`](../src/modloader.zig).

`modloader-windows_x86_64.dll` and `modloader-windows_x86.dll` implement the V3
runtime modloader. Instead of overwriting game files on disk (V1/V2), the CLI
and `upk v3 resolve` generate `<game>/.tempest/v3/manifest.json`, and
`modloader` redirects Win32 filesystem calls at runtime so the game reads
resolved outputs (deltas, merged INIs, localization files, JSON patches) and
shared AppData store files transparently.

## Injection

The CLI injects `modloader` **early**, before the game's entry point executes
its first file open:

- On Windows: `Tempest.CLI/Launcher/EarlyLaunch.cs` starts the process with
  `DEBUG_ONLY_THIS_PROCESS`, waits for the initial loader breakpoint, detaches,
  injects the DLL via `RemoteLoadLibrary`, updates `PackageHashes`, and resumes.
  It sets `_NO_DEBUG_HEAP=1`: without it Windows keeps its debug heap on after the
  detach, and the game takes minutes to start.
- Under Wine/Proton: `Tempest.CLI/inject/main.zig` supports
  `--launch <dll> -- <exe> [args...]` with the same loader-breakpoint flow.

Windows loads the DLLs the game imports before that point, so the hooks miss them. For the DLLs
mods put next to the executable, both launchers change the import names of each module as it is
mapped to the mod's file (`ImportRedirect.cs`, `inject/imports.zig`; in memory only), and put the
mod's folder in the game's `PATH` for functions forwarded to a DLL only the mod has. DLLs loaded
later go through the `LdrLoadDll` hook. Not covered: a DLL loaded later that itself imports one a
mod replaces, and under Wine a store path with non-ASCII characters.

Without the DLL (or with `--no-dlls`) the game starts unmodded: the CLI warns and prints
`[mods-not-loaded] <missing|disabled|failed>`, which the launcher shows. Clean instances then
install mods as V2, and `tempest mod migrate` refuses to move mods to V3.

A game started without Tempest (from Steam) gets no redirection either. `tempest mod migrate <game>
--to v2` writes the mods into the game folder instead; it refuses mods V2 cannot combine and puts
everything back when a step fails.

## Hooked Win32 APIs

Installed via `detourz` with a thread-local recursion guard:

- `CreateFileW`, `CreateFileA`
- `GetFileAttributesW`, `GetFileAttributesA`
- `GetFileAttributesExW`, `GetFileAttributesExA`
- `FindFirstFileW`, `FindFirstFileExW`, `FindFirstFileA`, `FindFirstFileExA`
- `FindNextFileW`, `FindNextFileA`, `FindClose`
- `LdrLoadDll` (ntdll), which every `LoadLibrary` ends in

Write-mode opens (`GENERIC_WRITE`, `FILE_WRITE_DATA`, `FILE_APPEND_DATA`) on
shared AppData store files are refused redirection so one instance can never
corrupt another instance's cached mod data.

## Environment variables

- `TEMPEST_V3_DISABLE=1`: skip installing hooks.
- `TEMPEST_V3_GAME_ROOT=<path>`: override game root discovery.
- `TEMPEST_V3_MANIFEST=<path>`: override manifest path.
- `TEMPEST_V3_LOG=<path>`: override log file path (default:
  `%TEMP%\tempest-modloader.log`).
