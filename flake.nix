{
	description = "Tempest development shell (NixOS)";

	# Pinned to nixos-unstable (anyzig and the .NET 10 SDK are current there);
	# the committed flake.lock pins the exact revision, so the shell is reproducible.
	inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

	outputs =
		{ self, nixpkgs }:
		let
			system = "x86_64-linux";
			pkgs = nixpkgs.legacyPackages.${system};

			# MinGW-w64 toolchains for the x86_64/i686-pc-windows-gnu DLL targets.
			# Each wrapper carries the whole prefixed toolchain (gcc, ar, objdump,
			# windres, ...). They are deliberately NOT in `packages`: their
			# cc-wrapper setup hooks would interleave their lib dirs into the
			# NIX_* environment every other wrapped compiler reads, leaking for
			# example x86_64 libs into i686 links. PATH and the per-target env
			# vars below are all that is needed.
			mingw64 = pkgs.pkgsCross.mingw-msvcrt-x86_64.buildPackages.gcc;
			mingw32 = pkgs.pkgsCross.mingw-msvcrt-i686.buildPackages.gcc;

			# C++ compilers for the Windows targets. nixpkgs' mingw gcc hardwires
			# emulated TLS, whose libgcc helper drags the mcfgthread runtime into
			# the DLL; every other platform (brew mingw-w64, MSVC) gives
			# `thread_local` native PE TLS, which the shipped DLLs rely on.
			# clang produces those native-TLS objects and stays libstdc++
			# compatible; gcc remains the C compiler (LuaJIT, udis86) and the
			# linker that rustc drives.
			clang64 = pkgs.pkgsCross.mingw-msvcrt-x86_64.buildPackages.clang;
			clang32 = pkgs.pkgsCross.mingw-msvcrt-i686.buildPackages.clang;

			# Rust's windows-gnu target spec unconditionally links -l:libpthread.a
			# (winpthreads), but nixpkgs' mingw runtime threads through mcfgthread
			# instead. nixpkgs ships the real winpthreads exactly for this purpose;
			# cargo gets its lib dir via the per-target RUSTFLAGS below.
			pthreads64 = pkgs.pkgsCross.mingw-msvcrt-x86_64.windows.pthreads;
			pthreads32 = pkgs.pkgsCross.mingw-msvcrt-i686.windows.pthreads;

			# The mingw gcc specs request mcfgthread when linking Windows
			# executables; its lib dir is normally supplied by the wrapper's
			# setup hook, which we keep off `packages` (see mingw64/mingw32).
			# Explicitly add both arch dirs to the link path for the LuaJIT host
			# tools (linux -> Wine); ld picks the matching one and the linked
			# tools import nothing beyond the system, so Wine needs no staging.
			mcfgthreads64 = pkgs.pkgsCross.mingw-msvcrt-x86_64.windows.mcfgthreads;
			mcfgthreads32 = pkgs.pkgsCross.mingw-msvcrt-i686.windows.mcfgthreads;
		in
		{
			devShells.${system}.default = pkgs.mkShell {
				packages = with pkgs; [
					# .NET 10 SDK (global.json: 10.0.100, rollForward: latestFeature).
					dotnet-sdk_10
					# NativeAOT publishing needs clang and zlib; clang also provides
					# the C/C++ compiler for Tempest.Scripting's host (ImGui) tests.
					clang
					zlib
					# `zig` shim dispatching by each build.zig.zon: 0.16.0
					# (Tempest.CLI/inject) and 0.15.2 (Tempest.Utils); downloads
					# the zig versions on first use.
					anyzig
					# rustup honors rust-toolchain.toml per project
					# (Tempest.StudioNative pins 1.99.1), same as on other platforms.
					rustup
					# The Win32 LuaJIT host tools run under wine
					# (scripts/luajit-hostcc32.sh).
					wineWow64Packages.stable
					# JS workspace; nodejs_22 includes corepack, and pnpm
					# resolves through corepack + the packageManager pin.
					nodejs_22
					# Task runner and its helpers (justfile).
					just
					rclone
					git
				];

				env = {
					DOTNET_CLI_TELEMETRY_OPTOUT = "1";
					COREPACK_ENABLE_DOWNLOAD_PROMPT = "0";
					# The nix stdenv exports CC/CXX pointing at the host compiler,
					# which the cc crate then wrongly uses when cross-compiling. Pin
					# the real toolchains per Windows target instead: gcc for C
					# (LuaJIT, udis86), the clang wrappers for C++ (native TLS).
					CC_x86_64_pc_windows_gnu = "x86_64-w64-mingw32-gcc";
					CXX_x86_64_pc_windows_gnu = "${clang64}/bin/x86_64-w64-mingw32-clang++";
					AR_x86_64_pc_windows_gnu = "x86_64-w64-mingw32-ar";
					CC_i686_pc_windows_gnu = "i686-w64-mingw32-gcc";
					CXX_i686_pc_windows_gnu = "${clang32}/bin/i686-w64-mingw32-clang++";
					AR_i686_pc_windows_gnu = "i686-w64-mingw32-ar";
					# Find the winpthreads libpthread.a at link time (see above).
					CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-L native=${pthreads64}/lib";
					# The i686 DLL links DWARF unwinding (x86_64 uses SEH) whose FDE
					# table locks nixpkgs implements via mcfgthread; satisfy those
					# references from the static archive — ld pulls only the needed
					# mutex/once members, so the DLL imports no runtime DLL, matching
					# what a brew toolchain embeds from its own libgcc_eh. Link args
					# land at the end of the line, so the mingw libs the archive's
					# members depend on follow it (archives resolve left to right).
					CARGO_TARGET_I686_PC_WINDOWS_GNU_RUSTFLAGS = "-L native=${pthreads32}/lib -L native=${mcfgthreads32}/lib -C link-arg=-l:libmcfgthread.a -C link-arg=-lmsvcrt -C link-arg=-lmingwex -C link-arg=-lmsvcrt -C link-arg=-lntdll -C link-arg=-lkernel32 -C link-arg=-lgcc";
				};

				shellHook = ''
					# Cross toolchain binaries (see mingw64/mingw32 above).
					export PATH="${mingw64}/bin:${mingw32}/bin:$PATH"

					# mcfgthread lib dirs for the LuaJIT host-tool exe links
					# (see mcfgthreads64/mcfgthreads32 above), via the standard
					# cc-wrapper env.
					export NIX_LDFLAGS="''${NIX_LDFLAGS:+$NIX_LDFLAGS }-L${mcfgthreads64}/lib -L${mcfgthreads32}/lib"

					# `corepack enable` cannot write into the read-only nix store, so
					# the pnpm shims live in a user cache dir first on PATH. They
					# resolve the packageManager pin (pnpm 11.9.0) exactly like on
					# other platforms. The wrapper in that dir makes a bare
					# `corepack enable` (just js-install) install its shims here
					# too, since corepack writes next to the `corepack` on PATH.
					# nodejs_22 already ships corepack built for its own Node, so
					# use that instead of a separate corepack package.
					corepackStore="${pkgs.nodejs_22}"
					corepackShims="$HOME/.cache/corepack-shims"
					mkdir -p "$corepackShims"
					if [ ! -x "$corepackShims/corepack" ] \
						|| [ "$(cat "$corepackShims/.store-path" 2>/dev/null)" != "$corepackStore" ] \
						|| [ ! -e "$corepackShims/pnpm" ]; then
						"$corepackStore/bin/corepack" enable --install-directory "$corepackShims"
						cat > "$corepackShims/corepack" <<EOF
#!/bin/sh
exec "$corepackStore/bin/corepack" "\$@"
EOF
						chmod +x "$corepackShims/corepack"
						printf '%s\n' "$corepackStore" > "$corepackShims/.store-path"
					fi
					if [ "''${PATH%%:*}" != "$corepackShims" ]; then
						export PATH="$corepackShims:$PATH"
					fi

					# rustup: adopt a default toolchain if none was ever selected,
					# and make sure the Windows DLL targets are installed. Missing
					# pieces download on first entry; after that these are no-ops.
					if command -v rustup >/dev/null 2>&1; then
						if ! rustup show active-toolchain >/dev/null 2>&1; then
							rustup default stable >/dev/null \
								|| echo "warning: rustup could not select the stable toolchain" >&2
						fi
						targets="$(rustup target list --installed 2>/dev/null || true)"
						for target in x86_64-pc-windows-gnu i686-pc-windows-gnu; do
							if ! grep -qx "$target" <<<"$targets"; then
								rustup target add "$target" >/dev/null \
									|| echo "warning: rustup could not install the $target target" >&2
							fi
						done
					fi
				'';
			};
		};
}
