#!/bin/sh
set -eu

repo="PRAVEENCHOURASIA01/kavach"
version="${KAVACH_VERSION:-latest}"
install_dir="${KAVACH_INSTALL_DIR:-$HOME/.local/bin}"

say() {
  printf '%s\n' "$*"
}

fail() {
  printf 'kavach install: %s\n' "$*" >&2
  exit 1
}

fetch() {
  case "$1" in
    https://*) proto="=https" ;;
    *) proto="=http,https" ;;
  esac
  if command -v curl > /dev/null 2>&1; then
    curl --proto "$proto" --proto-redir "$proto" -fsSL -o "$2" "$1" || fail "could not download $1"
  elif command -v wget > /dev/null 2>&1; then
    wget -q -O "$2" "$1" || fail "could not download $1"
  else
    fail "curl or wget is needed to download Kavach"
  fi
}

sha256() {
  if command -v sha256sum > /dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum > /dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    fail "sha256sum or shasum is needed to check the download"
  fi
}

main() {
  case "$(uname -s)" in
    Darwin) os=apple-darwin ;;
    Linux) os=unknown-linux-musl ;;
    *) fail "no prebuilt binaries for $(uname -s); build from source: https://github.com/$repo" ;;
  esac
  case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "no prebuilt binaries for $(uname -m); build from source: https://github.com/$repo" ;;
  esac
  if [ "$os" = apple-darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
    arch=aarch64
  fi
  target="$arch-$os"
  archive="kavach-$target.tar.gz"

  if [ -n "${KAVACH_DOWNLOAD_URL:-}" ]; then
    base="$KAVACH_DOWNLOAD_URL"
  elif [ "$version" = latest ]; then
    base="https://github.com/$repo/releases/latest/download"
  else
    case "$version" in
      v*) ;;
      *) version="v$version" ;;
    esac
    base="https://github.com/$repo/releases/download/$version"
  fi

  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT

  say "downloading $archive from $base"
  fetch "$base/$archive" "$tmp/$archive"
  fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS"
  expected="$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")"
  [ -n "$expected" ] || fail "SHA256SUMS has no entry for $archive"
  actual="$(sha256 "$tmp/$archive")"
  [ "$expected" = "$actual" ] || fail "checksum mismatch for $archive: expected $expected, got $actual"
  say "checksum ok: $actual"

  tar -xzf "$tmp/$archive" -C "$tmp"
  for b in kavach kavach-agent kavach-mcp; do
    [ -f "$tmp/kavach-$target/$b" ] || fail "$archive has no $b"
  done
  installed="$("$tmp/kavach-$target/kavach" --version)" || fail "the downloaded kavach does not run on this machine"

  mkdir -p "$install_dir"
  for b in kavach kavach-agent kavach-mcp; do
    cp "$tmp/kavach-$target/$b" "$install_dir/.$b.new"
    chmod 755 "$install_dir/.$b.new"
    mv -f "$install_dir/.$b.new" "$install_dir/$b"
  done
  say "installed $installed to $install_dir: kavach, kavach-agent, kavach-mcp"
  case ":$PATH:" in
    *":$install_dir:"*) ;;
    *) say "add it to your PATH: export PATH=\"$install_dir:\$PATH\"" ;;
  esac
  say ""
  say "Next, connect it to your assistant. For Claude Code:"
  say "  claude mcp add kavach -- \"$install_dir/kavach-mcp\" --root \"\$HOME/kavach-work\""
  say "More: https://github.com/$repo#use-it-with-your-ai-assistant"
}

main "$@"
