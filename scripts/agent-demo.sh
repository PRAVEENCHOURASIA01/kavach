#!/usr/bin/env bash
set -uo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo" || exit 1
model="${MODEL:-ollama:qwen2.5-coder:7b}"
attempts="${ATTEMPTS:-5}"
seed="${SEED:-0}"
cache="${HOME}/.cache/kavach"
stamp="$(date -u +%Y%m%d-%H%M%S)"
runs="$cache/runs/demo-$stamp"
scratch="$cache/scratch/demo-$stamp"
profile='(version 1)
(allow default)
(deny network-outbound (with send-signal SIGKILL))
(allow network-outbound (remote ip "localhost:*"))'

cargo build -q --release -p kavach-agent -p kavach-cli || exit 1
bin="$cache/target/release"
mkdir -p "$runs" "$scratch"

sandboxed() {
  if [ -x /usr/bin/sandbox-exec ]; then
    /usr/bin/sandbox-exec -p "$profile" "$@"
  else
    "$@"
  fi
}

summary="$runs/summary.md"
{
  echo "model: $model, max attempts: $attempts, seed: $seed"
  echo
  echo "| task | agent result | attempts | program output |"
  echo "|---|---|---:|---|"
} > "$summary"

for dir in tasks/*/; do
  task="$(basename "$dir")"
  work="$scratch/$task"
  cp -R "$dir" "$work"
  echo "== $task"
  sandboxed "$bin/kavach-agent" solve --model "$model" --task "$work/task.md" \
    --manifest "$work/kavach.toml" --max-attempts "$attempts" --seed "$seed" \
    --runs-dir "$runs/$task" --out "$work/main.kv" > "$work/agent.out" 2> "$work/agent.err"
  code=$?
  cat "$work/agent.err" "$work/agent.out"
  n=$(grep -c '^attempt [0-9]*: asking' "$work/agent.err")
  case $code in
    0) result="solved" ;;
    1) result="gave up" ;;
    5) result="permission request" ;;
    137) result="KILLED: non-local network contact" ;;
    *) result="exit $code" ;;
  esac
  output="-"
  if [ "$code" = 0 ]; then
    if [ -f "$work/stdin.txt" ]; then
      "$bin/kavach" run "$work/main.kv" < "$work/stdin.txt" > "$work/actual.txt" 2> "$work/run.err"
    else
      "$bin/kavach" run "$work/main.kv" < /dev/null > "$work/actual.txt" 2> "$work/run.err"
    fi
    rc=$?
    if [ $rc = 0 ] && cmp -s "$work/actual.txt" "$work/expected.txt"; then
      output="matches expected"
    else
      output="differs (exit $rc)"
      diff "$work/expected.txt" "$work/actual.txt" | head -20
      cat "$work/run.err"
    fi
  fi
  echo "| $task | $result | $n | $output |" >> "$summary"
done

echo
cat "$summary"
echo
echo "logs: $runs"
echo "programs and outputs: $scratch"
