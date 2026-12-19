#!/usr/bin/env bash
# Builds dist/kamina-<version>-1-x86_64.pkg.tar.zst. Needs Arch Linux with makepkg.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
version="$(grep -m1 '^version' "$root/Cargo.toml" | cut -d'"' -f2)"

cd "$root"
packaging/linux/build.sh

work="$root/target/arch-pkg"
rm -rf "$work"
cp -r "$root/target/linux-stage/kamina-$version-linux-x86_64" "$work"
sed "s/^pkgver=.*/pkgver=$version/" packaging/linux/PKGBUILD.release > "$work/PKGBUILD"

cd "$work"
PKGDEST="$root/dist" PKGEXT=.pkg.tar.zst CARCH=x86_64 makepkg -f --noconfirm --nodeps
echo "pacman package: $root/dist/kamina-$version-1-x86_64.pkg.tar.zst"
