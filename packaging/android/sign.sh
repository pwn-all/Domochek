#!/usr/bin/env bash
# Signs dist/*.apk with the key of the project: $ANDROID_KEYSTORE (the file in base64) and $ANDROID_KEYSTORE_PASSWORD.
# Run where nothing is built, so that the key never meets the code of others.
set -euo pipefail
cd "$(dirname "$0")/../../dist"
[ -n "${ANDROID_KEYSTORE:-}" ] || { echo "A release needs the signing key, see CONTRIBUTING.md." >&2; exit 1; }
key=$(mktemp)
trap 'rm -f "$key"' EXIT
base64 -d <<< "$ANDROID_KEYSTORE" > "$key"
for apk in *.apk; do
  "$ANDROID_HOME/build-tools/37.0.0/apksigner" sign --ks "$key" --ks-pass env:ANDROID_KEYSTORE_PASSWORD --v4-signing-enabled false "$apk"
  "$ANDROID_HOME/build-tools/37.0.0/apksigner" verify --print-certs "$apk"
  sha256sum "$apk" > "$apk.sha256"
done
