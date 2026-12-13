# MVP — release gates for this pass

All must be green before the handoff commit; exact commands and exit
codes are recorded per slice in [PROGRESS.md](PROGRESS.md).

## Library gates (vendor/tdlib-rs)

- `cargo test` (see TESTING.md deviation for the `-p tdlib-rs` form)
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo fmt --all -- --check`
- Compile-pin test green (COMPATIBILITY.md surface)
- Gift regression: payload without `background` parses; with
  `background` parses as `Some(_)`
- Drift tests: unknown `Update` `@type` round-trips; missing builtin
  field parses; mistyped field errors without panic
- Generated output contains no `from_value(...).unwrap()`
- Regen pin: generated hash == committed pin for `api_1.8.61.tl`

## Downstream gates (client, read-only verification)

- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all`
- `tools/check-doc-links.ps1`
- `cargo run -- --mock --smoke`
- `gitleaks protect --staged` clean per commit;
  `gitleaks git .` at delivery

## Invariants

- tdjson pin still 1.8.61; `tdjson.sha256` untouched; download still
  hash-verifies before use; runtime version gate untouched (td-core).
- No file outside `vendor/tdlib-rs/**` and `docs/lib/**` in any commit
  of this pass (except a cargo-regenerated root `Cargo.lock`, which is
  reported as a proposal, not committed here).
