.PHONY: fmt lint test license-check quality

fmt:
	cargo fmt --all
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets --all-features -- -D warnings

test:
	cargo test --workspace --all-features --all-targets

license-check:
	cargo deny check

quality: fmt lint test license-check
