.PHONY: setup fmt check check-slow sample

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

# One test at a time, because a second one would change the measured times.
check-slow:
	cargo test --workspace --release --locked -- --ignored --test-threads=1

sample:
	cargo build --locked --package trasker --package trasker-server --bins --example sample
	@cargo run --quiet --locked --package trasker-server --example sample -- "$(CURDIR)/target/samples" "$(NAME)"
