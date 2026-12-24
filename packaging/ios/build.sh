#!/usr/bin/env bash
# Build the iPhone and iPad app on a Mac with Xcode.
#   packaging/ios/build.sh OUT.ipa         for devices; unsigned, to be signed by a sideloading tool
#   packaging/ios/build.sh --simulator DIR  leaves Spotifast.app in DIR
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
export IPHONEOS_DEPLOYMENT_TARGET=14.0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [[ $1 == --simulator ]]; then
    target=aarch64-apple-ios-sim platform=iPhoneSimulator
    mkdir -p "$2"
    app=$(cd "$2" && pwd)/Spotifast.app
else
    target=aarch64-apple-ios platform=iPhoneOS
    out=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
    app=$work/Payload/Spotifast.app
fi
cargo build --release --locked --manifest-path "$root/Cargo.toml" -p spotifast --bin spotifast --target "$target"

rm -rf "$app"
mkdir -p "$app"
cp "${CARGO_TARGET_DIR:-$root/target}/$target/release/spotifast" "$app/"
sed -e "s/@VERSION@/$version/" -e "s/@PLATFORM@/$platform/" "$here/Info.plist" >"$app/Info.plist"
plutil -lint "$app/Info.plist"
icon() {
    sips -z "$2" "$2" "$here/icon.png" --out "$app/AppIcon$1.png" >/dev/null
}
icon 60x60@2x 120
icon 60x60@3x 180
icon 76x76@2x~ipad 152
icon 83.5x83.5@2x~ipad 167
codesign --force --sign - "$app"

if [[ $platform == iPhoneOS ]]; then
    rm -f "$out"
    (cd "$work" && zip -q -r "$out" Payload)
    ls -l "$out"
fi
