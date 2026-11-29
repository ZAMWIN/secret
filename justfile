build:  cargo build
run:    RUST_LOG=${RUST_LOG:-info,tg_rs=debug} cargo run
mock:   cargo run -- --mock
report: cargo run -- --mem-report
test:   cargo test --all
fmt:    cargo fmt --all
clippy: cargo clippy --all-targets --all-features -- -D warnings
check:  fmt clippy test
