build:
    cargo build

run:
    RUST_LOG=${RUST_LOG:-info,tg_rs=debug} cargo run

test:
    cargo test --all

fmt:
    cargo fmt --all

clippy:
    cargo clippy --all -- -D warnings

check: fmt clippy test
