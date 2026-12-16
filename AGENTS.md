# AGENTS.md

tg-rs is a keyboard-first native Telegram client for Windows. Read
[ARCHITECTURE.md](docs/ARCHITECTURE.md) before starting a feature.

## Stack

- Rust 2021, MSRV 1.88; Tokio;
  grammers 0.12 (MTProto, **frozen escape hatch**, ADR 0010); TDLib via
  vendored `tdlib-rs` (**default backend**); Iced 0.14.0 (tiny-skia
  **default renderer**, ADR 0011; wgpu opt-in).
- `dotenvy` reads `.env` only at runtime; `thiserror` in library modules,
  `anyhow` at boundaries; `tracing` for logs (network details at debug level).
- New dependencies are limited to `iced` (wgpu/tiny-skia/tokio/svg/image/lazy),
  `chrono` (clock/std), `image` (png/jpeg/webp), `arboard`, `rfd`,
  `serde`/`serde_json` (derive), `toml`, `rand`, `tdlib-rs` (TDLib JSON
  client, ADR 0009), and Windows-gated `windows`
  (shell/COM/GDI/window/process APIs). Existing tokio, grammers, dirs,
  tracing, thiserror, anyhow, dotenvy, aes/ctr/sha2 may be kept.

## Architecture

- `crates/layout-core/`: pure wrapping, bubble width and date labels. No deps.
- `crates/tg-core/`: grammers protocol adapter, `SqliteSession`, live update
  stream and the SOCKS5→obfuscated2 proxy bridge. Preserve proxy behaviour and
  session format; no UI types here. The grammers path is **frozen** (ADR
  0010): no new features, security/build fixes only, until it retires after
  the TDLib live smoke. Parts the TDLib path still uses (proxy bridge, perf,
  pixel decode) stay maintained.
- `crates/td-core/`: TDLib transport (ADR 0009): the `tdjson` client, its
  update stream and the sign-in driver. The protocol adapter (`TdTg`, live
  bridge, markup) lives in `tg-app`; the app reaches the protocol only through
  the `TgClient` seam, and `tdlib_rs` types stay inside the three td-* modules
  there. No UI types here.
- TDLib calls are typed `tdlib_rs` functions through `td-core`/the `tg-app`
  adapter only — never raw JSON strings. Verify names against the generated
  types of the **vendored** `tdlib-rs` and `reference/td` at the **pinned
  tdjson 1.8.61** (upstream `main` may differ — the `gift.background`
  lesson); check [docs/tdlib-cookbook.md](docs/tdlib-cookbook.md) and extend
  it in the same change. Every new call needs a fixture/unit test where the
  mapping is pure. Message/chat-bearing calls go through `td_core::call`
  (panic containment).
- Renderer: tiny-skia is the default (ADR 0011). Decode before render: image
  kinds render only from decoded rasters (tiny-skia panics on undecodable
  path handles); never rely on image `border_radius` (avatars use a software
  circular mask). New image views follow the same rule.
- Storage: `optimizeStorage` goes only through the `TgClient` seam / pure
  `storage_plan`. Never promise an absolute cap (empty file-type filters
  spare thumbnails/photos/stickers/wallpapers; immunity window applies).
  Directory inspection is sizes/counts only, never listings.
- Memory: use the canonical metric vocabulary in [MEMORY.md](docs/MEMORY.md)
  §0 (headless `--mem-report` ≠ Working Set ≠ WMI `WorkingSetPrivate`); every
  figure names binary, renderer, backend, scenario, time. Headless ≠ GUI.
- `crates/tg-app/`: the ONLY writer of `State`. `Worker` takes `UserAction`
  and `LiveEvent`, emits immutable `Delta` snapshots. UI actions are
  prioritised with a biased `tokio::select!`; no lock is held across an await.
- `crates/tg-ui/`: Iced rendering only. Views render `State`, callbacks emit
  `Message`/`UserAction`; no grammers, async network calls, file decoding or
  blocking I/O in callbacks.
- Test all app workflows with `MockTg`. Preferences, drafts and window state
  are atomically replaced JSON in `dirs::data_dir()/tg-rs/`; panel geometry is
  TOML in the same directory. Never use the session file for preferences.

## Verification and security

1. Write a regression test before implementing new logic. Each new module needs
   a doc comment and at least one test. Aim for files of about 150 lines.
2. No `unwrap()`, `expect()`, `panic!()`, `todo!()` or `unimplemented!()` in
   runtime code; return errors and handle expected failure paths.
3. Run `cargo fmt --all`, `cargo fmt --all -- --check`,
   `cargo clippy --all-targets --all-features -- -D warnings`,
   `cargo test --all` before each commit. Run clippy regularly beyond
   commit gates too (at least weekly on the working tree, without
   `-D warnings` when only counting/reporting, exit code still
   captured) so lint drift is noticed before it compounds; likewise
   clean build artifacts regularly (`cargo clean` in `vendor/tdlib-rs`
   first — its `target/` is tens of GiB; scan disk sizes when free
   space on the build drive drops). Run `gitleaks protect --staged`
   after staging and `gitleaks git .` at delivery. Keep commits local.
   **Library doc boundary (standing, owner 2026-12-14):** the library
   agent may append one entry to this `docs/PROGRESS.md` and edit
   `docs/TDLIB_RS_VENDOR.md` (current vendor state, single source);
   `crates/` remains read-only for that agent. For the 2026-12-14
   single-source promotion only, cross-links/banners in
   `docs/TDLIB_RS_REVIEW.md`, `docs/tdlib-cookbook.md`, `PORTING.md`,
   `NOTICE` and `docs/ARCHITECTURE.md` are also in scope; this is not
   a general licence to edit other client docs.
   **Capture exit codes without a pipe** (PowerShell pipelines mask
   failures — the clippy test-lints lesson): redirect to a file or read
   `$LASTEXITCODE` before any `Select-Object`. When `just` is absent
   from PATH, run its recipes' underlying tools directly (e.g.
   `tools/check-doc-links.ps1`) and record the gap; do not fix the tool
   in a docs-only slice.
4. Never read `.env*` or real session files. Credentials come from runtime
   dotenvy/environment, never from code, tests or logs. Do not exercise real
   Telegram accounts in automated checks. Only `--mock` is allowed for smoke.
5. Keep `reference/` read-only. GPLv3 ports cite the upstream path and function
   in the source and [PORTING.md](PORTING.md).
6. Keep `SqliteSession`; protect it with mode `0600` on Unix. Preserve grammers
   `stream_updates`, pts/qts/seq persistence, `FLOOD_WAIT` backoff and SRP.
7. Record stage evidence in [PROGRESS.md](docs/PROGRESS.md) and design trade-offs in
   [DECISIONS.md](docs/decisions/DECISIONS.md). Mark live checks Manual-pending.

## Working principles

- Keep it simple. Do the simplest thing that fully does what was asked. No abstraction, option or defensive check that nothing requires. Go further only to prevent: a crash, data loss, a security failure, wrong data shown as right, or a state that never recovers.
- Each crate has its own AGENTS.md map (responsibility, where new code goes, invariants, what to leave alone). A change that needs a different shape updates the map in the same task.
- Requests are of two kinds. Must-reach (send, edit, delete, read): never cancelled on chat switch. Relevance-bound (history, avatars, media previews): cancelled with the selection epoch; stale results are ignored.
- Server error 406 is never shown to the user.
- Debug/perf instrumentation stays a thin single-call seam; no counters or observers woven into production logic.
- Persisted JSON: new fields get #[serde(default)]; keep a version field; old files must still load.
- Commits: one plain subject line, no assistant trailers, no backup branches before history rewrites.
- Process levels: trivial (UI-only) / normal (tests first) / risky (tg-core, read state, session: the owner reviews the diff).
- Honesty rule: only functionality backed by code (and, for design
  ports, a PORTING.md row + value-pinning test + owner screenshot diff
  in the same commit) gets doc rows. Unbacked surfaces stay out of
  FEATURES/provenance tables — no claiming a port that is not built.
- Invariants that must not regress are recorded in
  [ARCHITECTURE.md](docs/ARCHITECTURE.md) §«Invariants» (bridge
  subscribe timing, theme thread-local + `feed_revision`, icon
  `from_bytes` + luminance alpha, tray thread, test-DC guard, QR
  no-log rule, pinned-message next-select semantics). A change that
  alters one updates that section in the same commit.

## Docs and process conventions

- Docs are English, terse. One fact, one home (single-source map):
  MVP.md = release gates; BACKLOG.md = order; PROGRESS.md = evidence
  journal (append-only, never restate test counts — link the run-log);
  ROADMAP.md = phase history + FINISH-1; FEATURES.md = Auto/Manual-pending
  matrix; STATUS.md = audit table + ignored tests; MEMORY.md = metrics;
  STORAGE.md = disk policy; MANUAL_TESTS.md = archived checklist (the
  owner tests interactively and reports to PROGRESS.md);
  DECISIONS.md = decision registry.
- Statuses are exactly `Auto`, `Manual-pending`, `OWNER DECISION`.
  Timestamps carry `+04:00`. No secrets, paths or ids in docs; examples use
  placeholders only. Live claims are Manual-pending until the owner runs them.
- Process: written plan → owner «погнали» → sequential slices, tests first.
  One agent owns a file at a time (e.g. `td_real.rs`). >5 iterations on one
  problem → record Manual-pending in PROGRESS and move on. Gates + one
  commit per slice; `git add` by explicit doc/code paths only, never `-A`;
  BACKLOG.md order is owner-ordered — never reshuffle or mark done/deferred
  without the owner. Live checks are owner-only; automated tests are
  mock/fixtures only.

## Feature gate

- No new feature slice while any High finding in [docs/AUDIT.md](docs/AUDIT.md) is open, unless the owner has marked it "deferred" in that file.
- Each slice: tests first, one commit, a [docs/PROGRESS.md](docs/PROGRESS.md) entry with a "Manual-pending" line listing what the owner must check live.
- The agent never picks the next slice; it takes the top item of [docs/BACKLOG.md](docs/BACKLOG.md) (owner-ordered).
- Slices touching tg-core, read state, session or the update stream are "risky": stop after the tests and wait for owner review of the diff.
