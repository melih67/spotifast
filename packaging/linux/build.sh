#!/usr/bin/env bash
# Build a Debian package and a plain archive for this machine's architecture:
#   packaging/linux/build.sh OUT_DIR
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
out=$(realpath -m "$1")
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
debian=$(dpkg --print-architecture)
arch=$(uname -m | sed 's/aarch64/arm64/')
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

cargo build --release --locked --manifest-path "$root/Cargo.toml" -p spotifast
program=${CARGO_TARGET_DIR:-$root/target}/release/spotifast

package=$work/deb
install -D -m 755 "$program" "$package/usr/bin/spotifast"
install -D -m 644 "$root/app/assets/icon.png" "$package/usr/share/icons/hicolor/256x256/apps/spotifast.png"
install -D -m 644 "$root/app/assets/icon.svg" "$package/usr/share/icons/hicolor/scalable/apps/spotifast.svg"
install -D -m 644 "$root/app/assets/fonts/OFL.txt" "$package/usr/share/doc/spotifast/Inter-font-license.txt"
install -d "$package/usr/share/applications" "$package/DEBIAN"
sed 's|@EXEC@|spotifast|g' "$root/packaging/spotifast.desktop.in" >"$package/usr/share/applications/spotifast.desktop"
cat >"$package/DEBIAN/control" <<CONTROL
Package: spotifast
Version: $version
Architecture: $debian
Maintainer: melih67 <52856626+melih67@users.noreply.github.com>
Section: sound
Priority: optional
Installed-Size: $(du -sk "$package/usr" | cut -f1)
Depends: libc6 (>= 2.35), libssl3 | libssl3t64, libegl1, libgl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Recommends: pulseaudio-utils, xdg-utils, fonts-noto-color-emoji
Homepage: https://github.com/melih67/spotifast
Description: Fast, native Spotify client
 Plays music through Soloist, Spotify's own headless player, which has to be
 downloaded from Spotify. Needs Spotify Premium. Not affiliated with Spotify.
CONTROL
dpkg-deb --root-owner-group --build "$package" "$out/spotifast-linux-$arch.deb"

folder=$work/spotifast-$version
install -D -m 755 "$program" "$folder/spotifast"
install -m 755 "$root/packaging/install.sh" "$folder/"
install -m 644 "$root/packaging/spotifast.desktop.in" "$root/app/assets/icon.png" "$root/app/assets/icon.svg" "$folder/"
install -m 644 "$root/app/assets/fonts/OFL.txt" "$folder/Inter-font-license.txt"
tar -C "$work" -czf "$out/spotifast-linux-$arch.tar.gz" "spotifast-$version"
ls -l "$out"
