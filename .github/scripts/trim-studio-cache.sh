#!/usr/bin/env bash
# Leaves in Tempest.StudioNative only what the next build can use, before it is cached: our own
# crates change with every push, and Ruffle's history and test movies are most of its checkout.
set -euo pipefail
cd "$(dirname "$0")/../../Tempest.StudioNative"

for profile in dev release; do
	cargo clean --profile "$profile" -p tempest-studio-native -p tempest-assets -p tempest-unrealscript -p tempest-upk
done
rm -rf vendor/ruffle/.git vendor/ruffle/tests/tests/swfs
