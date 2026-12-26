.PHONY: setup fmt check sample

setup:
	git config core.hooksPath .githooks

fmt:
	cargo fmt --all

check:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --locked -- -D warnings
	cargo test --workspace --locked
	RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items --locked
	cargo machete
	scripts/check-crate-layers.sh

sample:
	cargo build --locked --package trasker --package trasker-server --bins --example sample
	@cargo run --quiet --locked --package trasker-server --example sample -- "$(CURDIR)/target/samples" "$(NAME)"
