#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: scripts/homebrew-formula.sh <version> <SHA256SUMS> [download base URL]}"
sums="${2:?usage: scripts/homebrew-formula.sh <version> <SHA256SUMS> [download base URL]}"
version="${version#v}"
base="${3:-https://github.com/PRAVEENCHOURASIA01/kavach/releases/download/v$version}"

sum() {
  local s
  s=$(awk -v f="kavach-$1.tar.gz" '$2 == f || $2 == "*" f { print $1 }' "$sums")
  if [ -z "$s" ]; then
    echo "$sums has no entry for kavach-$1.tar.gz" >&2
    exit 1
  fi
  echo "$s"
}

mac_arm=$(sum aarch64-apple-darwin)
mac_intel=$(sum x86_64-apple-darwin)
linux_arm=$(sum aarch64-unknown-linux-musl)
linux_intel=$(sum x86_64-unknown-linux-musl)

cat <<FORMULA
class Kavach < Formula
  desc "Run AI-written code with only the permissions you approve"
  homepage "https://github.com/PRAVEENCHOURASIA01/kavach"
  version "$version"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "$base/kavach-aarch64-apple-darwin.tar.gz"
      sha256 "$mac_arm"
    end
    on_intel do
      url "$base/kavach-x86_64-apple-darwin.tar.gz"
      sha256 "$mac_intel"
    end
  end

  on_linux do
    on_arm do
      url "$base/kavach-aarch64-unknown-linux-musl.tar.gz"
      sha256 "$linux_arm"
    end
    on_intel do
      url "$base/kavach-x86_64-unknown-linux-musl.tar.gz"
      sha256 "$linux_intel"
    end
  end

  def install
    bin.install "kavach", "kavach-agent", "kavach-mcp"
  end

  test do
    assert_equal "kavach #{version}\\n", shell_output("#{bin}/kavach --version")
    (testpath/"kavach.toml").write <<~TOML
      [package]
      name = "brew-test"

      [permissions]
      stdout = true
    TOML
    (testpath/"main.kv").write <<~KAVACH
      fn main() -> Unit needs stdout {
          stdout.println("hello from kavach");
      }
    KAVACH
    assert_equal "hello from kavach\\n", shell_output("#{bin}/kavach run main.kv")
  end
end
FORMULA
