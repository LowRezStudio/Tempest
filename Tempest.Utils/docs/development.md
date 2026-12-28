# Native injection utilities

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

- `Tempest.Utils/` — Zig package (Zig 0.15.2): the [`faststart`](faststart.md) DLL the CLI injects
  (8.1 Win64 client only), and the [`modloader`](modloader.md) DLLs that load V3 mods (Win64 and Win32)

## Zig / native utils commands

```bash
just utils                 # Debug
just utils ReleaseFast     # any -Doptimize value
just utils-release         # ReleaseSmall (what the launcher bundle ships)
# or explicitly, from each package directory (build from cwd, not --build-file:
# zig's --build-file-from-outside form corrupts the relative cache)
cd Tempest.Utils && zig build -Doptimize=Debug
```

Artifacts land in `Tempest.Utils/zig-out/bin/`; the launcher bundle consumes
`faststart-windows_x86_64.dll`, `modloader-windows_x86_64.dll` and `modloader-windows_x86.dll`
(`scripts/build-cli.js` builds them). On macOS 26 with zig <0.16 the
`zign` wrapper is needed; the justfile and build-cli.js pick it up automatically when it is on
`PATH` (`ZIG=... just utils` overrides).
