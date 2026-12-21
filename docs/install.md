# Installing Kavach

Kavach ships three programs, and every method below installs all three:

- `kavach` checks, runs and approves programs;
- `kavach-mcp` is the MCP server for AI assistants;
- `kavach-agent` is a write-check-retry loop for a local model.

## One line (macOS and Linux)

```bash
curl -fsSL https://github.com/PRAVEENCHOURASIA01/kavach/releases/latest/download/install.sh | sh
```

The script:

- picks the build for your system: a Mac with Apple silicon or an Intel processor, or Linux on x86_64 or arm64;
- downloads it from the GitHub release and checks it against the release's `SHA256SUMS`;
- runs `kavach --version` before installing, so a build that can't run on your machine is never installed;
- copies the three programs to `~/.local/bin`, and tells you if that folder isn't on your `PATH`.

It doesn't use `sudo`, and it changes no other files. The whole script runs only once it has fully downloaded, so a dropped connection can't run part of it.

To read the script before running it, download it first:

```bash
curl -fsSLO https://github.com/PRAVEENCHOURASIA01/kavach/releases/latest/download/install.sh
sh install.sh
```

Settings, as environment variables:

| Variable | Default | Meaning |
|---|---|---|
| `KAVACH_VERSION` | `latest` | the release to install, such as `v0.3.0` |
| `KAVACH_INSTALL_DIR` | `~/.local/bin` | where the programs go |
| `KAVACH_DOWNLOAD_URL` | the GitHub release | a folder that holds the archives and `SHA256SUMS`, such as a mirror |

## Homebrew (macOS and Linux)

```bash
brew install PRAVEENCHOURASIA01/kavach/kavach
```

The [tap](https://github.com/PRAVEENCHOURASIA01/homebrew-kavach) installs the same prebuilt binaries, checked against their SHA-256, into `$(brew --prefix)/bin`. `brew upgrade` picks up new releases once the tap's formula is updated.

## By hand

Download `kavach-<target>.tar.gz` and `SHA256SUMS` from the [latest release](https://github.com/PRAVEENCHOURASIA01/kavach/releases/latest). Each archive holds `kavach`, `kavach-agent` and `kavach-mcp`, with the README and license.

| System | Target |
|---|---|
| Mac with Apple silicon | `aarch64-apple-darwin` |
| Mac with an Intel processor | `x86_64-apple-darwin` |
| Linux on x86_64 | `x86_64-unknown-linux-musl` |
| Linux on arm64 | `aarch64-unknown-linux-musl` |

```bash
grep kavach-aarch64-apple-darwin.tar.gz SHA256SUMS | shasum -a 256 -c     # sha256sum -c on Linux
tar -xzf kavach-aarch64-apple-darwin.tar.gz
mkdir -p ~/.local/bin && cp kavach-aarch64-apple-darwin/kavach* ~/.local/bin/
```

**Linux builds are static.** They need no system libraries, so they run on any distribution. CI runs them on Alpine, Debian 11, Rocky Linux 8 and Amazon Linux 2. They don't need the system's CA certificates either, because HTTPS uses the Mozilla roots built into the binary.

**macOS builds are not signed** with an Apple Developer ID. Files downloaded with `curl`, the installer or Homebrew run as they are. A file downloaded with a browser is quarantined; clear it with `xattr -d com.apple.quarantine ~/.local/bin/kavach*`.

## Check where a build came from

The release workflow attests each archive and `install.sh` with GitHub's build provenance. With the GitHub CLI:

```bash
gh attestation verify kavach-aarch64-apple-darwin.tar.gz --repo PRAVEENCHOURASIA01/kavach
```

This checks that the file was built by this repository's release workflow, from a recorded commit, and hasn't changed since.

## From source

You need Rust from [rustup](https://rustup.rs).

```bash
git clone https://github.com/PRAVEENCHOURASIA01/kavach && cd kavach
rustup target add wasm32-unknown-unknown
cargo build --release
```

The binaries end up in `~/.cache/kavach/target/release/`, as set by `.cargo/config.toml`.

## Uninstall

```bash
rm ~/.local/bin/kavach ~/.local/bin/kavach-agent ~/.local/bin/kavach-mcp
```

With Homebrew, run `brew uninstall kavach` instead.

Kavach also keeps two folders, which you can delete to remove everything:

- `~/.config/kavach/` holds your approvals;
- `~/.cache/kavach/` holds the MCP audit log and run logs.
