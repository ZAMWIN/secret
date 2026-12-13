# TESTING — gate deviations and how to run them

2026-12-13 +04:00.

## Deviation 1: `-p tdlib-rs` from the root does not work

The vendored crate is loaded via `[patch.crates-io]` and is not a
root-workspace member: `cargo test -p tdlib-rs` from the repo root
fails with "cannot be tested because it is not a member of the
workspace", and running cargo inside `vendor/tdlib-rs/` fails with
"current package believes it's in a workspace when it's not".

Fix applied in L0 (inside write scope): an empty `[workspace]` table
in `vendor/tdlib-rs/Cargo.toml` (and `.orig`). Library gates then run
with working directory `vendor/tdlib-rs/`:

1. `cargo test`
2. `cargo clippy --all-targets --all-features -- -D warnings`
3. `cargo fmt --all -- --check`

Root `cargo fmt --all` does not cover the vendor crate, so the
vendor-local fmt check above is required in addition to the root one.

## Deviation 2: feature unification in downstream runs

`cargo test --all` at the root builds `tdlib-rs` with the `download-tdlib`
feature from td-core (and the client build script). The vendor-local
`cargo test` without features exercises the pure parsing/observer code
only; `--all-features` is covered by the clippy gate compilation.
Where a test needs the download feature (sha256 file parsing), it is
gated accordingly and also compiled by the all-features clippy run.

## Rules

- Each gate command separately; exit code read immediately
  (`$LASTEXITCODE`); never the pipeline's code. Redirect output to a
  log file when it is long, read the tail in a separate step.
- Tests are mock/fixture only. No live account, no real session files.
- Integration tests under `vendor/tdlib-rs/tests/` are not discovered:
  the manifest sets `autotests = false`. Unit tests live in the
  modules under test (`src/lib.rs`, `src/observer.rs`, `build.rs`,
  generator crates).
