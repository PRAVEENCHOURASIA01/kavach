#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
target_dir=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
kavach="$target_dir/debug/kavach"
if [ ! -x "$kavach" ]; then
  echo "build first: $kavach is missing"
  exit 1
fi

for f in examples/*/*/main.kv; do
  "$kavach" fmt --check "$f"
done
for f in examples/accept/*/main.kv; do
  "$kavach" check "$f"
done
for f in examples/reject/*/main.kv; do
  if "$kavach" check "$f" 2>/dev/null; then
    echo "$f was accepted but must be rejected"
    exit 1
  fi
done
echo "examples: all accept examples check, all reject examples fail"
