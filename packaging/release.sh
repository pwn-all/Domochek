#!/usr/bin/env bash
# Builds release archives: ./packaging/release.sh [aarch64|x86_64|android]
#   → dist/domochek-<version>-<arch>.tar.gz and dist/get.sh, or dist/domochek-<version>-android.apk
set -euo pipefail
cd "$(dirname "$0")/.."
arch=${1:-aarch64}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# get.sh looks for the archive under the version in Cargo.toml.
[ "${GITHUB_REF_TYPE:-}" != tag ] || [ "$GITHUB_REF_NAME" = "v$version" ] || { echo "The tag $GITHUB_REF_NAME is not v$version." >&2; exit 1; }
(cd web && npm ci --silent && npm run build)
# Neither the home folder of whoever builds nor the clock ends up in the release.
export RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=domochek"
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}
[ "$arch" != android ] || exec packaging/android/build.sh "$version"
cargo build --release --locked --target "$arch-unknown-linux-gnu"
program=${CARGO_TARGET_DIR:-target}/$arch-unknown-linux-gnu/release/domochek
glibc=$(grep -aoE 'GLIBC_2\.[0-9]+' "$program" | sort -V | tail -1)
[ "$(printf '%s\n' "$glibc" GLIBC_2.36 | sort -V | tail -1)" = GLIBC_2.36 ] || { echo "This program needs $glibc, and install.sh promises Debian 12 (2.36): build it on Debian 12." >&2; exit 1; }
name=domochek-$version-$arch
rm -rf "dist/$name" && mkdir -p "dist/$name"
python3 packaging/notices.py "$arch-unknown-linux-gnu" > "dist/$name/THIRD-PARTY.txt"
cp "$program" packaging/{install.sh,domochek.service,domochek-update.path,domochek-update.service,go2rtc.service,go2rtc.yaml} LICENSE-MIT LICENSE-APACHE "dist/$name/"
python3 packaging/notices.py "$arch-unknown-linux-gnu" sbom > "dist/$name/sbom.cdx.json"
tar -C dist --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" -cf - "$name" | gzip -n > "dist/$name.tar.gz"
(cd dist && sha256sum "$name.tar.gz" | tee "$name.tar.gz.sha256")
sed "s/@VERSION@/$version/" packaging/get.sh > dist/get.sh
