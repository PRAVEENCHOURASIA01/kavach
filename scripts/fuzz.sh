#!/usr/bin/env bash
set -euo pipefail

seconds="${1:-600}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cache="${HOME}/.cache/kavach/fuzz"
corpus="${cache}/corpus/parse"
artifacts="${cache}/artifacts/parse"
mkdir -p "$corpus" "$artifacts"

for f in "$repo"/examples/*/*/main.kv "$repo"/crates/kavach-check/tests/golden/*.kv; do
  cp "$f" "$corpus/seed-$(basename "$(dirname "$f")")-$(basename "$f")"
done

toolchain="${KAVACH_FUZZ_TOOLCHAIN:-nightly-2026-08-15}"
nightly_bin="$(rustup run "$toolchain" rustc --print sysroot)/bin"

cd "$repo/fuzz"
PATH="${nightly_bin}:${HOME}/.cargo/bin:${PATH}" cargo fuzz run parse \
  --target-dir "${HOME}/.cache/kavach/fuzz-target" \
  "$corpus" -- \
  -max_total_time="$seconds" \
  -artifact_prefix="$artifacts/" \
  -max_len=4096 \
  -print_final_stats=1
