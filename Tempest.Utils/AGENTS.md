# Tempest.Utils

Zig 0.15.2 package producing native DLLs the CLI injects into Paladins clients:

- `faststart-windows_x86_64.dll` — startup-time fixes for the 8.1 Win64 client.
- `modloader-windows_x86_64.dll` / `modloader-windows_x86.dll` — V3 runtime
  Win32 filesystem redirection driven by `.tempest/v3/manifest.json`.

Apply the [root guide](../AGENTS.md).

## Build (repository root)

```sh
just utils
just utils ReleaseFast
just utils-release
```

Or run `zig build -Doptimize=Debug` from this directory. Host unit tests run
with `zig build test`, and Wine integration test harnesses build with
`zig build test-harness`.

- Always build from the package directory. Zig's external `--build-file` form
  breaks the relative cache.
- ReleaseSmall is the launcher bundle's optimization mode.
- Output in `zig-out/bin/` is generated, not source.
- On macOS 26 with Zig < 0.16, use the existing `zign` wrapper detection or `ZIG`
  override rather than introducing a different build path.
- `faststart` patches one known game build only; read [faststart](docs/faststart.md)
  before changing it, and measure before keeping a new patch.
- For V3 runtime redirection details, read [modloader](docs/modloader.md).

See [build/artifact details](docs/development.md) and
[sidecar CI](../Tempest.Launcher/docs/releases.md) when changing packaging.
