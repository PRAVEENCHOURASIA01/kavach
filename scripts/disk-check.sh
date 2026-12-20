#!/usr/bin/env bash
set -euo pipefail

limit_mb=50
project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cache_dir="${HOME}/.cache/kavach"

project_kb=$(du -sk "$project_dir" | cut -f1)
project_mb=$(( (project_kb + 1023) / 1024 ))

echo "project: $project_dir"
du -sh "$project_dir"
if [ -d "$cache_dir" ]; then
  echo "cache:   $cache_dir"
  du -sh "$cache_dir"
else
  echo "cache:   $cache_dir (absent)"
fi

if [ -d "$project_dir/target" ]; then
  echo "FAIL: $project_dir/target exists; cargo was run from outside the repo and ignored .cargo/config.toml. Delete it."
  exit 1
fi

large=$(find "$project_dir" -path "$project_dir/.git" -prune -o -type f -size +5M -print)
if [ -n "$large" ]; then
  echo "FAIL: files over 5 MB in project:"
  echo "$large"
  exit 1
fi

if [ "$project_mb" -gt "$limit_mb" ]; then
  echo "FAIL: project is ${project_mb} MB, limit is ${limit_mb} MB"
  exit 1
fi
echo "OK: project is ${project_mb} MB (limit ${limit_mb} MB)"
