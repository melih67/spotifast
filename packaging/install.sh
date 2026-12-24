#!/usr/bin/env bash
# Install Spotifast for the current user. No root needed.
#   install.sh              install, building it first when run from the source code
#   install.sh --uninstall  remove everything this script installed
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$data/spotifast/bin
launcher=$HOME/.local/bin/spotifast
entry=$data/applications/spotifast.desktop
icons=$data/icons/hicolor

refresh() {
    update-desktop-database -q "$data/applications" 2>/dev/null || true
    # Desktops notice new icons through the theme directory's timestamp.
    touch "$icons"
    gtk-update-icon-cache -qtf "$icons" 2>/dev/null || true
}

if [[ ${1:-} == --uninstall ]]; then
    rm -f "$bin/spotifast" "$launcher" "$entry" \
        "$icons/256x256/apps/spotifast.png" "$icons/scalable/apps/spotifast.svg"
    refresh
    echo "Removed. Settings (~/.config/spotifast), cache and Soloist were left in place."
    exit
fi

if [[ -x $here/spotifast ]]; then
    program=$here/spotifast assets=$here
else
    root=$(dirname "$here")
    cargo build --release --manifest-path "$root/Cargo.toml" -p spotifast
    program=${CARGO_TARGET_DIR:-$root/target}/release/spotifast assets=$root/app/assets
fi

# Installing over a running binary fails in place; replacing the file does not.
install -D -m 755 "$program" "$bin/spotifast.new"
mv -f "$bin/spotifast.new" "$bin/spotifast"

mkdir -p "$(dirname "$launcher")" "$(dirname "$entry")"
printf '#!/bin/sh\nexec "%s" "$@"\n' "$bin/spotifast" >"$launcher"
chmod 755 "$launcher"
sed "s|@EXEC@|$launcher|g" "$here/spotifast.desktop.in" >"$entry"
install -D -m 644 "$assets/icon.png" "$icons/256x256/apps/spotifast.png"
install -D -m 644 "$assets/icon.svg" "$icons/scalable/apps/spotifast.svg"
refresh

echo "Installed. Start Spotifast from your app launcher, or run: spotifast"
if [[ ! -x $bin/soloist && ! -x $HOME/.local/bin/soloist && ! -x /usr/local/bin/soloist ]]; then
    echo "Playback also needs Spotify Soloist; see the README for how to add it."
fi
