#!/usr/bin/env bash
# Puts the Developer ID certificate into a keychain of its own and tells
# Tempest.StudioNative/scripts/bundle.sh to sign with it, and to notarize when there is an Apple ID.
set -euo pipefail

if [[ -z ${APPLE_CERTIFICATE:-} ]]; then
	echo "No certificate: the app is signed ad-hoc."
	exit 0
fi
keychain="$RUNNER_TEMP/signing.keychain-db"
password=$(openssl rand -hex 16)
echo "$APPLE_CERTIFICATE" | base64 --decode >"$RUNNER_TEMP/cert.p12"
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$RUNNER_TEMP/cert.p12" -P "$APPLE_CERTIFICATE_PASSWORD" -A -t cert -f pkcs12 -k "$keychain"
rm "$RUNNER_TEMP/cert.p12"
security set-key-partition-list -S apple-tool:,apple: -k "$password" "$keychain"
security list-keychains -d user | tr -d ' "' | xargs security list-keychains -d user -s "$keychain"
echo "APPLE_SIGNING_IDENTITY=$APPLE_SIGNING_IDENTITY" >>"$GITHUB_ENV"
if [[ -n ${APPLE_ID:-} ]]; then
	xcrun notarytool store-credentials tempest --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --keychain "$keychain"
	echo "APPLE_NOTARY_PROFILE=tempest" >>"$GITHUB_ENV"
fi
