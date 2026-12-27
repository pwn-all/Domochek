#!/usr/bin/env bash
# Builds the Android app that is a hub. Called by `packaging/release.sh android`   → dist/domochek-<version>-android.apk
# Needs ANDROID_HOME with the versions below, a JDK 21, Go and the three Rust targets.
# It is signed with a key made up on this machine, good for trials; sign.sh puts the project's own in its place.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$1
tools=$ANDROID_HOME/build-tools/37.0.0
ndk=$ANDROID_HOME/ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
app=packaging/android
api=$(sed -n 's/.*minSdkVersion="\([0-9]*\)".*/\1/p' $app/AndroidManifest.xml)
# The manifest names things of newer Androids; the code is compiled against the oldest one, so that the compiler refuses what is
# not there yet.
newest=$ANDROID_HOME/platforms/android-36/android.jar
sdk=$ANDROID_HOME/platforms/android-$api/android.jar
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
out=$target/android
rm -rf "$out" && mkdir -p "$out"/{apk/lib,assets,gen,classes} dist

# Android's name, Rust's, clang's, Go's.
kinds=(arm64-v8a:aarch64-linux-android:aarch64-linux-android:arm64 armeabi-v7a:armv7-linux-androideabi:armv7a-linux-androideabi:arm x86_64:x86_64-linux-android:x86_64-linux-android:amd64)
targets=()
for kind in "${kinds[@]}"; do
  IFS=: read -r _ rust cc _ <<< "$kind"
  under=${rust//-/_}
  export "CC_$under=$ndk/$cc$api-clang" "AR_$under=$ndk/llvm-ar" "CARGO_TARGET_${under^^}_LINKER=$ndk/$cc$api-clang"
  targets+=(--target "$rust")
done
cargo build --release --locked "${targets[@]}"

# The camera server is made from source: the program for Linux cannot see the network interfaces of Android.
# checklinkname: https://github.com/wlynxg/anet, which finds them, reaches into Go's own library.
go2rtc=$(sed -n 's/^GO2RTC_VERSION=//p' packaging/install.sh)
GOMODCACHE=$(go env GOMODCACHE)
export GOMODCACHE GOPATH=$target/go
for kind in "${kinds[@]}"; do
  IFS=: read -r abi rust cc go <<< "$kind"
  CGO_ENABLED=1 CC=$ndk/$cc$api-clang GOOS=android GOARCH=$go go install -trimpath -ldflags="-s -w -checklinkname=0" "github.com/AlexxIT/go2rtc@$go2rtc"
  mkdir "$out/apk/lib/$abi"
  cp "$target/$rust/release/domochek" "$out/apk/lib/$abi/libdomochek.so"
  cp "$GOPATH/bin/android_$go/go2rtc" "$out/apk/lib/$abi/libgo2rtc.so"
done

cp packaging/go2rtc.yaml LICENSE-MIT LICENSE-APACHE "$out/assets/"
python3 packaging/notices.py aarch64-linux-android > "$out/assets/THIRD-PARTY.txt"
python3 packaging/notices.py aarch64-linux-android sbom > "$out/assets/sbom.cdx.json"
mkdir "$out/drawable-nodpi" && cp web/public/icon-maskable.png "$out/drawable-nodpi/icon_front.png"
"$tools/aapt2" compile --dir $app/res -o "$out/res.zip"
"$tools/aapt2" compile "$out/drawable-nodpi/icon_front.png" -o "$out"
IFS=. read -r major minor patch <<< "$version"
"$tools/aapt2" link -o "$out/app.apk" -I "$newest" --manifest $app/AndroidManifest.xml --java "$out/gen" -A "$out/assets" \
  --version-name "$version" --version-code $((major * 10000 + minor * 100 + patch)) "$out/res.zip" "$out"/*.flat
javac -source 8 -target 8 -Xlint:all,-options -Werror -encoding UTF-8 -bootclasspath "$sdk:$tools/core-lambda-stubs.jar" -d "$out/classes" $(find "$out/gen" $app/src -name '*.java')
"$tools/d8" --release --min-api "$api" --lib "$sdk" --output "$out/apk" $(find "$out/classes" -name '*.class')
jar --update --file "$out/app.apk" --no-manifest --date "$(date -u -d "@$SOURCE_DATE_EPOCH" +%FT%TZ)" -C "$out/apk" .
"$tools/zipalign" -f 4 "$out/app.apk" "$out/aligned.apk"
name=domochek-$version-android.apk
key=$target/trial.jks
[ -e "$key" ] || keytool -genkeypair -keystore "$key" -storepass trial-only -alias trial -dname CN=trial -keyalg RSA -keysize 3072 -validity 10000
"$tools/apksigner" sign --ks "$key" --ks-pass pass:trial-only --v4-signing-enabled false --out "dist/$name" "$out/aligned.apk"
(cd dist && sha256sum "$name" | tee "$name.sha256")
