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

1. `cargo test --features download-tdlib`
2. `cargo clippy --all-targets --features download-tdlib,bots-only-api -- -D warnings`
3. `cargo fmt --all -- --check`

`--all-features` is **not** usable in this crate: the upstream
features are mutually exclusive (`docs`/`pkg-config`/`download-tdlib`
and `static`/`pkg-config` pairs `compile_error!`), so the clippy gate
pins the two features the client and CI actually combine. The vendor
`dev` profile keeps `opt-level = 1` because the generated serde impls
for ~150-variant enums overflow the stack at `opt-level = 0`; a cold
vendor compile therefore takes roughly 10–13 minutes here — run the
gate in the background and read the exit code, do not shorten it.

Root `cargo fmt --all` does not cover the vendor crate, so the
vendor-local fmt check above is required in addition to the root one.

The vendor workspace has three members; `cargo test` at its root only
tests the `tdlib-rs` package, so the generator and parser are gated
explicitly (lib-session-2, after S5 added the emitter tests):

1. `cargo test -p tdlib-rs-gen --lib`
2. `cargo test -p tdlib-rs-parser --all-targets` (also builds and
   tests `examples/schema_diff.rs`)
3. `cargo clippy --workspace --all-targets -- -D warnings` (covers
   all three members; the feature-pinned clippy run above covers the
   main crate)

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
