build:  cargo build
run:    RUST_LOG=${RUST_LOG:-info,tg_rs=debug} cargo run
mock:   cargo run -- --mock
smoke:  cargo run -- --mock --smoke
report: cargo run -- --mem-report
test:   cargo test --all
fmt:    cargo fmt --all
clippy: cargo clippy --all-targets --all-features -- -D warnings
check:  fmt clippy test generated-check
generated-check:
    powershell -NoProfile -ExecutionPolicy Bypass -File tools/check-generated.ps1
vendor-test:
    powershell -NoProfile -ExecutionPolicy Bypass -File tools/test-vendor.ps1
docs-check:
    powershell -NoProfile -ExecutionPolicy Bypass -File tools/check-doc-links.ps1
commits:
    powershell -NoProfile -ExecutionPolicy Bypass -File tools/generate-commits.ps1
