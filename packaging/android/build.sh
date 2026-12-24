#!/usr/bin/env bash
# Build the Android app for phones and TVs: packaging/android/build.sh OUT.apk [ABI...]
# Needs the Android SDK (ANDROID_HOME) and NDK (ANDROID_NDK_HOME). Signs with KEYSTORE and
# KEYSTORE_PASSWORD, or with a throwaway key when they are not set.
set -euo pipefail

out=$(realpath -m "$1")
shift
abis=("${@:-arm64-v8a}")
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
platform=$(ls -d "$ANDROID_HOME"/platforms/android-3? | sort -V | tail -1)
llvm=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
target_dir=${CARGO_TARGET_DIR:-$root/target}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
IFS=. read -r major minor patch <<<"$version"
min_sdk=24

for abi in "${abis[@]}"; do
    case $abi in
        arm64-v8a) target=aarch64-linux-android clang=$target ;;
        armeabi-v7a) target=armv7-linux-androideabi clang=armv7a-linux-androideabi ;;
        x86_64) target=x86_64-linux-android clang=$target ;;
        x86) target=i686-linux-android clang=$target ;;
        *) echo "unknown ABI $abi" >&2 && exit 2 ;;
    esac
    name=${target//-/_}
    export "CC_$name=$llvm/$clang$min_sdk-clang" "AR_$name=$llvm/llvm-ar"
    export "CARGO_TARGET_${name^^}_LINKER=$llvm/$clang$min_sdk-clang"
    # Newer devices load memory in pages of 16 KB.
    cargo rustc --release --locked --manifest-path "$root/app/Cargo.toml" --lib --crate-type cdylib --target "$target" \
        -- -C link-arg=-Wl,-z,max-page-size=16384
    install -D "$target_dir/$target/release/libspotifast.so" "$work/lib/$abi/libspotifast.so"
done

"$tools/aapt2" compile --dir "$here/res" -o "$work/res.zip"
"$tools/aapt2" link -o "$work/app.apk" -I "$platform/android.jar" --manifest "$here/AndroidManifest.xml" \
    --min-sdk-version $min_sdk --target-sdk-version 34 \
    --version-code $((major * 10000 + minor * 100 + patch)) --version-name "$version" "$work/res.zip"
(cd "$work" && zip -q -r app.apk lib)
"$tools/zipalign" -f -p 4 "$work/app.apk" "$work/aligned.apk"

if [[ -z ${KEYSTORE:-} ]]; then
    echo "No KEYSTORE: signing with a throwaway key. Such a build cannot update an installed release."
    KEYSTORE=$work/key KEYSTORE_PASSWORD=throwaway
    keytool -genkeypair -keystore "$KEYSTORE" -storepass "$KEYSTORE_PASSWORD" -alias spotifast \
        -keyalg RSA -keysize 2048 -validity 30 -dname CN=Test
fi
export KEYSTORE_PASSWORD
"$tools/apksigner" sign --ks "$KEYSTORE" --ks-pass env:KEYSTORE_PASSWORD --out "$out" "$work/aligned.apk"
"$tools/apksigner" verify "$out"
rm -f "$out.idsig"
ls -l "$out"
