#!/usr/bin/env bash
set -euo pipefail

cache_dir="${HOME}/.cache/kavach"
case "$cache_dir" in
  "${HOME}/.cache/kavach") ;;
  *) echo "refusing to delete unexpected path: $cache_dir"; exit 1 ;;
esac
if [ -d "$cache_dir" ]; then
  du -sh "$cache_dir"
  rm -rf "$cache_dir"
  echo "deleted $cache_dir"
else
  echo "nothing to delete: $cache_dir"
fi
