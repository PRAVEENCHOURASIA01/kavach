#!/bin/sh
set -eu

bin="$(cd "${1:?usage: scripts/smoke-test.sh <folder with the kavach binaries>}" && pwd)"
repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

for b in kavach kavach-agent kavach-mcp; do
  "$bin/$b" --version
done

cp -R "$repo/examples/accept/16-invoice-report" "$work/report"
(cd "$work/report" && "$bin/kavach" run main.kv) > "$work/report.out"
grep -q '"Acme Ltd": 1560.55,' "$work/report.out"
grep -q '"overdue": 2,' "$work/report.out"
echo "run: invoice report ok"

cp -R "$repo/examples/reject/01-undeclared-fs" "$work/reject"
if (cd "$work/reject" && "$bin/kavach" check main.kv) > "$work/reject.out" 2>&1; then
  echo "check: a program that reads a file without permission was accepted"
  exit 1
fi
grep -q 'error\[E0301\]' "$work/reject.out"
echo "check: undeclared file read rejected with E0301"

mkdir "$work/mcp"
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  | "$bin/kavach-mcp" --root "$work/mcp" > "$work/mcp.out"
grep -q '"kavach_run"' "$work/mcp.out"
echo "mcp: tools listed"

if [ "${KAVACH_SMOKE_NETWORK:-1}" = 1 ]; then
  mkdir "$work/net"
  printf '%s\n' '[package]' 'name = "smoke-https"' '' '[permissions]' 'net_connect = ["example.com:443"]' 'stdout = true' > "$work/net/kavach.toml"
  printf '%s\n' \
    'fn main() -> Result<Unit, Error> needs net.connect("example.com:443"), stdout {' \
    '    let r = net.http_get("https://example.com/")?;' \
    '    stdout.println("status " ++ int.to_str(r.status));' \
    '    Ok(())' \
    '}' > "$work/net/main.kv"
  (cd "$work/net" && "$bin/kavach" run main.kv) > "$work/net.out"
  grep -qx 'status 200' "$work/net.out"
  echo "net: https request ok"
fi
echo "smoke test passed"
