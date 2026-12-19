#!/bin/sh
# Builds Kamina and installs it for the current user.
set -eu
cd "$(dirname "$0")"
prefix="${PREFIX:-$HOME/.local}"
cargo build --release
install -Dm755 target/release/kamina "$prefix/bin/kamina"
install -Dm644 assets/kamina.desktop "$prefix/share/applications/kamina.desktop"
install -Dm644 assets/kamina.svg "$prefix/share/icons/hicolor/scalable/apps/kamina.svg"
echo "Installed to $prefix. To open folders with Kamina by default, run:"
echo "  xdg-mime default kamina.desktop inode/directory"
