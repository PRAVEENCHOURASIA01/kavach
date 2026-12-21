#!/usr/bin/env bash
set -euo pipefail

seconds="${1:-600}"
target="${2:-parse}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cache="${HOME}/.cache/kavach/fuzz"
corpus="${cache}/corpus/${target}"
artifacts="${cache}/artifacts/${target}"
mkdir -p "$corpus" "$artifacts"

if [ "$target" = parse ]; then
  for f in "$repo"/examples/*/*/main.kv "$repo"/crates/kavach-check/tests/golden/*.kv; do
    cp "$f" "$corpus/seed-$(basename "$(dirname "$f")")-$(basename "$f")"
  done
else
  for f in "$repo"/examples/*/*/kavach.toml; do
    cp "$f" "$corpus/seed-$(basename "$(dirname "$f")").toml"
  done
  printf '%s' "http://api.example.com:8080/a?b=c" > "$corpus/seed-url"
  printf '%s' "https://api.example.com/v1?x=1" > "$corpus/seed-url-https"
  printf '%s' "https://a?" > "$corpus/seed-url-https-query"
  printf '%s' "./data/../x/./y" > "$corpus/seed-path"
fi

toolchain="${KAVACH_FUZZ_TOOLCHAIN:-nightly-2026-08-15}"
nightly_bin="$(rustup run "$toolchain" rustc --print sysroot)/bin"

cd "$repo/fuzz"
PATH="${nightly_bin}:${HOME}/.cargo/bin:${PATH}" cargo fuzz run "$target" \
  --target-dir "${HOME}/.cache/kavach/fuzz-target" \
  "$corpus" -- \
  -max_total_time="$seconds" \
  -artifact_prefix="$artifacts/" \
  -max_len=4096 \
  -print_final_stats=1
