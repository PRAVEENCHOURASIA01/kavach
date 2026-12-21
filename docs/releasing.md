# Releasing Kavach

Releases are built, tested and published by `.github/workflows/release.yml`. Pushing a tag `vX.Y.Z` starts it.

## Steps

1. Set `version` in `[workspace.package]` in `Cargo.toml`. Then run `cargo build` to update `Cargo.lock`, and `cargo metadata -q --manifest-path fuzz/Cargo.toml --format-version 1 > /dev/null` to update `fuzz/Cargo.lock`.
2. Write the release notes in `docs/releases/vX.Y.Z.md`. The workflow refuses to publish without them.
3. Run `make ci`, commit, push, and wait for CI to pass.
4. Optional: do a dry run with `gh workflow run release.yml`. It builds and tests everything but publishes nothing.
5. Tag and push:

   ```bash
   git tag -a vX.Y.Z -m "Kavach vX.Y.Z"
   git push origin vX.Y.Z
   ```

6. Follow the run with `gh run watch`.
7. Update the formula in the Homebrew tap (see [Homebrew](#homebrew)).

## What the workflow checks

**build**, one job per target:

| Target | Runner | Notes |
|---|---|---|
| `aarch64-apple-darwin` | `macos-latest` | |
| `x86_64-apple-darwin` | `macos-latest` | cross-compiled; tested under Rosetta |
| `x86_64-unknown-linux-musl` | `ubuntu-latest` | static |
| `aarch64-unknown-linux-musl` | `ubuntu-24.04-arm` | static |

- `scripts/release-build.sh` builds with `--locked` and packages `kavach-<target>.tar.gz` with the three programs, the README and the license. It fails if a binary contains the build machine's home folder or checkout path.
- `scripts/smoke-test.sh` runs on each build. It checks `--version`, runs `examples/accept/16-invoice-report`, checks that `examples/reject/01-undeclared-fs` fails with E0301, lists the MCP tools, and makes an HTTPS request to example.com.
- The Linux builds run the same smoke test in Alpine 3.20, Debian 11, Rocky Linux 8 and Amazon Linux 2 containers.

**installer**, on Ubuntu and macOS, serves the built files from a local web server.

- `install.sh` installs them, and the smoke test runs on the installed copy.
- A copy of `SHA256SUMS` with one wrong hash must make `install.sh` fail with "checksum mismatch" and install nothing.
- On Ubuntu, `install.sh` also runs in an Alpine container, which has `wget` but no `curl`.
- On macOS, `scripts/homebrew-formula.sh` writes a formula for the local files, and Homebrew installs it from a local tap and runs its test.

**publish** runs only for tags, after build and installer pass.

- It checks that the tag matches the version in `Cargo.toml` and that the notes exist.
- It writes `SHA256SUMS` for the archives and `install.sh`.
- It attests their build provenance with `actions/attest-build-provenance`.
- It creates the GitHub release.

**verify**, on Ubuntu and macOS, runs after publish.

- It installs the release with the documented `releases/latest` one-liner and checks the installed version. It retries for up to two minutes while the latest link catches up.
- It verifies the provenance of the downloaded archive with `gh attestation verify`.

## Homebrew

`scripts/homebrew-formula.sh` writes a formula that installs a release's prebuilt binaries, checked against `SHA256SUMS`. Its test runs `kavach --version` and a hello-world program. The installer job tests it before every release.

The tap is [PRAVEENCHOURASIA01/homebrew-kavach](https://github.com/PRAVEENCHOURASIA01/homebrew-kavach), so users can run `brew install PRAVEENCHOURASIA01/kavach/kavach`. Its own workflow installs and tests the formula from the public tap on macOS and Linux after every push. To update it after a release, run this in a clone of the tap:

```bash
gh release download vX.Y.Z --repo PRAVEENCHOURASIA01/kavach --pattern SHA256SUMS
path/to/kavach/scripts/homebrew-formula.sh X.Y.Z SHA256SUMS > Formula/kavach.rb
rm SHA256SUMS
```

Then commit and push the formula, and check that the tap's workflow passes.

## Keeping build paths out of binaries

- `scripts/release-build.sh` sets `--remap-path-prefix` for the checkout and the home folder.
- `kavach-run/build.rs` remaps the runtime library's source folder when it compiles it to WebAssembly.
- `aws-lc-sys` builds its C code with `-ffile-prefix-map`.
- The release build checks the result with `strings`, so a leak fails the build rather than shipping.

## Building one target on this machine

```bash
./scripts/release-build.sh aarch64-apple-darwin
```

The archive goes to `~/.cache/kavach/dist/`, or to `$KAVACH_DIST` if set, never into the project folder.
