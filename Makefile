.PHONY: kavach-clean disk-check ci

kavach-clean:
	./scripts/kavach-clean.sh

disk-check:
	./scripts/disk-check.sh

ci:
	cargo fmt --all --check
	rustfmt --check --edition 2024 crates/kavach-rt/rt.rs
	cargo clippy --all-targets -- -D warnings
	cargo build --locked
	cargo test --locked
	./scripts/check-examples.sh
	@if command -v shellcheck > /dev/null; then shellcheck install.sh scripts/*.sh; else echo "shellcheck is not installed here; CI runs it"; fi
	./scripts/disk-check.sh
