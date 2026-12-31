#!/bin/sh
# Builds once, then runs every group of tests side by side.
cargo test --quiet --no-run || exit 1
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
groups="--lib"
for file in tests/*.rs; do groups="$groups --test=$(basename "$file" .rs)"; done
for group in $groups; do
  (cargo test "$group" -- --nocapture >"$out/$group" 2>&1; echo $? >"$out/$group.code") &
done
wait
failed=0
for group in $groups; do
  if [ "$(cat "$out/$group.code")" = 0 ]; then
    echo "$group: $(grep 'test result' "$out/$group")"
  else
    failed=1
    cat "$out/$group"
  fi
done
exit $failed
