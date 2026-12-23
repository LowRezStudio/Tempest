#!/usr/bin/env bash
# Leaves only the toolchain Tempest.StudioNative pins. The cache key covers every installed one, so
# the runner image's own would drop the cache each time the image is updated.
set -euo pipefail
cd "$(dirname "$0")/../../Tempest.StudioNative"

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
rustup toolchain install "$channel" --profile minimal --component clippy --no-self-update ${CARGO_BUILD_TARGET:+--target "$CARGO_BUILD_TARGET"}
rustup default "$channel"
for toolchain in $(rustup toolchain list --quiet); do
	[[ $toolchain == "$channel"-* ]] || rustup toolchain uninstall "$toolchain"
done
echo "CARGO_INCREMENTAL=0" >>"$GITHUB_ENV"
