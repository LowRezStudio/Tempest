#!/usr/bin/env bash
# Fails when a program in the given folders is not for Apple silicon, or is not signed: macOS
# refuses to start an unsigned one there, and the Intel Macs that build them would not notice.
set -euo pipefail

count=0
for dir in "$@"; do
	for f in "$dir"/*; do
		file -b "$f" | grep -q Mach-O || continue
		archs=$(lipo -archs "$f")
		if [[ $archs != *arm64* ]]; then
			echo "::error::$f is for $archs"
			exit 1
		fi
		# Its own signature, not the seal of the app around it.
		if ! codesign -dv "$f" 2>&1 | grep -q '^Signature'; then
			echo "::error::$f is not signed"
			exit 1
		fi
		echo "$f: $archs, macOS $(vtool -show-build "$f" | sed -n 's/^ *minos //p' | head -1) and later"
		count=$((count + 1))
	done
done
[[ $count -gt 0 ]] || { echo "::error::No programs in $*"; exit 1; }
