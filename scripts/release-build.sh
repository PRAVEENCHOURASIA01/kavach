#!/usr/bin/env bash
set -euo pipefail

target="${1:?usage: scripts/release-build.sh <target triple>}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dist="${KAVACH_DIST:-$HOME/.cache/kavach/dist}"
cd "$repo"

case "$target" in
  *-linux-musl) export "CC_${target//-/_}=musl-gcc" ;;
esac
export RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$repo=kavach"

cargo build --release --locked --target "$target" -p kavach-cli -p kavach-agent -p kavach-mcp

target_dir=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
name="kavach-$target"
stage="$dist/$name"
rm -rf "$stage" "$dist/$name.tar.gz"
mkdir -p "$stage"
for b in kavach kavach-agent kavach-mcp; do
  cp "$target_dir/$target/release/$b" "$stage/$b"
  if strings "$stage/$b" | grep -F -e "$HOME" -e "$repo"; then
    echo "$b contains a build path"
    exit 1
  fi
done
cp LICENSE README.md "$stage/"

if tar --version 2>/dev/null | grep -q GNU; then
  tar --owner=0 --group=0 --numeric-owner --sort=name -czf "$dist/$name.tar.gz" -C "$dist" "$name"
else
  COPYFILE_DISABLE=1 tar --no-xattrs --numeric-owner --uid 0 --gid 0 -czf "$dist/$name.tar.gz" -C "$dist" "$name"
fi

if command -v sha256sum >/dev/null 2>&1; then
  (cd "$dist" && sha256sum "$name.tar.gz")
else
  (cd "$dist" && shasum -a 256 "$name.tar.gz")
fi
ls -l "$dist/$name.tar.gz"
