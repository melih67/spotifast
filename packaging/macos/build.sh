#!/usr/bin/env bash
# Build Spotifast.app and a disk image for Macs with Apple silicon: packaging/macos/build.sh OUT.dmg
# Leaves the app next to the image too.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
out=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
app=$(dirname "$out")/Spotifast.app
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
target=aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=11.0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo build --release --locked --manifest-path "$root/Cargo.toml" -p spotifast --target $target
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/icon.iconset" "$work/image"
cp "${CARGO_TARGET_DIR:-$root/target}/$target/release/spotifast" "$app/Contents/MacOS/"
sed "s/@VERSION@/$version/" "$here/Info.plist" >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
for size in 16 32 128 256 512; do
    sips -z $size $size "$here/icon.png" --out "$work/icon.iconset/icon_${size}x$size.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$here/icon.png" --out "$work/icon.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$work/icon.iconset" -o "$app/Contents/Resources/Spotifast.icns"
# Apple silicon runs nothing without a signature; this one names nobody.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

cp -R "$app" "$work/image/"
ln -s /Applications "$work/image/Applications"
rm -f "$out"
hdiutil create -quiet -volname Spotifast -srcfolder "$work/image" -format UDZO "$out"
ls -l "$out"
