#!/usr/bin/env bash
# Builds dist/kamina-<version>-linux-x86_64.tar.gz
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
version="$(grep -m1 '^version' "$root/Cargo.toml" | cut -d'"' -f2)"
name="kamina-$version-linux-x86_64"
stage="$root/target/linux-stage/$name"

cd "$root"
cargo build --release --locked
rm -rf "$stage" && mkdir -p "$stage" "$root/dist"
cp target/release/kamina packaging/linux/install.sh packaging/linux/kamina.desktop packaging/linux/kamina.portal packaging/linux/*.service assets/kamina.svg LICENSE README.md "$stage/"
tar -C "$root/target/linux-stage" -czf "$root/dist/$name.tar.gz" "$name"
echo "archive: $root/dist/$name.tar.gz"
