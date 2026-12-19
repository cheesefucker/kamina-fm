#!/usr/bin/env bash
# Installs Kamina for the current user: the bundled binary, or a fresh build from the source tree.
set -euo pipefail

prefix="${PREFIX:-$HOME/.local}"
here="$(cd "$(dirname "$0")" && pwd)"
uninstall=0
for argument in "$@"; do
    case "$argument" in
        --uninstall) uninstall=1 ;;
        --prefix=*) prefix="${argument#--prefix=}" ;;
        *) echo "usage: install.sh [--prefix=DIR] [--uninstall]"; exit 1 ;;
    esac
done

bin="$prefix/bin"
applications="$prefix/share/applications"
icons="$prefix/share/icons/hicolor"

refresh() {
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$applications" >/dev/null 2>&1 || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q "$icons" >/dev/null 2>&1 || true
}

if [ "$uninstall" = 1 ]; then
    rm -f "$bin/kamina" "$applications/kamina.desktop" "$icons/scalable/apps/kamina.svg"
    refresh
    echo "Kamina is removed. Your settings are still in ~/.config/kamina"
    exit 0
fi

if [ -x "$here/kamina" ]; then
    binary="$here/kamina"
    icon="$here/kamina.svg"
else
    root="$(cd "$here/../.." && pwd)"
    (cd "$root" && cargo build --release --locked)
    binary="$root/target/release/kamina"
    icon="$root/assets/kamina.svg"
fi

install -Dm755 "$binary" "$bin/kamina"
install -Dm644 "$icon" "$icons/scalable/apps/kamina.svg"
mkdir -p "$applications"
sed "s|^Exec=kamina|Exec=$bin/kamina|" "$here/kamina.desktop" > "$applications/kamina.desktop"
refresh
echo "Kamina is installed in $bin"
echo "To open folders with it by default: xdg-mime default kamina.desktop inode/directory"
