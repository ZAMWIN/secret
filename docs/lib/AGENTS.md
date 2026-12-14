# AGENTS.md — library pass rules (vendor/tdlib-rs + docs/lib)

> Owner decision (2026-12-14 +04:00): former gate markers are kept in HTML comments only; public development proceeds. The earlier no-publishing scope is superseded for future work; other invariants are unchanged. Live checks are not claimed as passed - PASS entries stay in the evidence journal.


## Ownership

- WRITE: `vendor/tdlib-rs/**`, `docs/lib/**` only.
- READ-ONLY: everything else. `git add` by explicit own paths only,
  never `-A`. One commit per slice, local only, no force-push.
- Own journal: `docs/lib/PROGRESS.md` (append-only). Client
  `docs/PROGRESS.md` is not touched; client follow-ups are proposals.
- Standing exception (owner 2026-12-14): the library agent MAY
  append **one entry** to the main `docs/PROGRESS.md` (a separate
  improvement record) and edit `docs/TDLIB_RS_VENDOR.md`
  (single source for the vendor's current state). For the
  2026-12-14 single-source promotion only, cross-links/banners in
  `docs/TDLIB_RS_REVIEW.md` (historical), `docs/tdlib-cookbook.md`,
  `PORTING.md`, `NOTICE`, `docs/ARCHITECTURE.md` are in scope too.
  All other client files — notably `crates/` and root manifests —
  stay read-only; a future session must not read the old blanket
  ban as forbidding these specific paths, nor expand it beyond them.
- Never commit `reference/`, `dist/`, tdjson cache, `.obsidian/`.

## Hard invariants

- tdjson pin **1.8.61**, its SHA-256 (`vendor/tdlib-rs/tdjson.sha256`)
  and the cache `%LOCALAPPDATA%\tg-rs\td-cache` are not changed in
  this pass. Vitlav's default download path (v1.5.0 = tdjson 1.8.71)
  is **not** enabled here; the pinned download stays.
- Public API used by the client ([COMPATIBILITY.md](COMPATIBILITY.md),
  ~52 functions) stays source-compatible. Breaking change → proposal
  or shim, not an edit in `crates/`.
- No publishing the crate/fork, no external remotes, no client
  git-dependency switch.
- No `.env*`/session/db/files access. No live network/account use
  beyond the already-pinned build-time tdjson download cache.
- Pending items (tdjson <!-- OWNER DECISION --> 1.8.71 upgrade, static single-exe,
  public fork, dependency policy) are recorded, never decided here.

## Gates (verbatim rule, lesson 2026-12-12: piped gate is not a gate)

Run on EACH slice, each command separately, capture the exit code
immediately (`$LASTEXITCODE` / `set -e`). Never pipe gate output
through `tee`/`Out-String`/`Select-Object` and call the pipeline's
code the gate's code. Redirect to a log file if needed, then read
`$LASTEXITCODE` before any formatting command.

1. Library: `cargo test -p tdlib-rs` — deviation: the vendored crate
   is not a root-workspace member, so run it in `vendor/tdlib-rs/`
   (after its empty `[workspace]` table) and record the deviation.
2. `cargo clippy -p tdlib-rs --all-targets --all-features -- -D warnings`
   (same working-directory deviation).
3. `cargo fmt --all -- --check` (root) **and** `cargo fmt --all -- --check`
   in `vendor/tdlib-rs/` (root `--all` does not cover the vendor).
4. Downstream: `cargo clippy --all-targets --all-features -- -D warnings`;
   `cargo test --all`; `tools/check-doc-links.ps1`;
   `cargo run -- --mock --smoke`.

- Clippy red = slice not ready, commit forbidden. Fix **all** warnings
  in `vendor/**`. `#[allow(...)]` only with a justification comment
  plus a `docs/lib/PROGRESS.md` line; no blanket crate-level allow.
- Clippy red in `crates/` caused by this pass → shim/proposal;
  `crates/` is not edited.
- `gitleaks protect --staged` clean on every commit.
- PROGRESS entries name the exact gate commands and exit codes.

## Process

- Tests first per slice; then library gates; then downstream gates;
  then commit; then a PROGRESS entry with a live-check line. <!-- Manual-pending -->
- Commit subjects: `feat(lib)` / `fix(lib)` / `docs(lib)` / `test(lib)`.
- >5 iterations on one problem → blocker in PROGRESS, move on.
  Breaking API → proposal. Code vs doc conflict → open question, no guess.
- Statuses in use: `Auto`. <!-- `Manual-pending` --><!-- `OWNER DECISION` -->
  Timestamps carry `+04:00`. No secrets, paths or ids in docs.
