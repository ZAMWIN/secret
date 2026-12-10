# AGENTS.md

tg-rs is a keyboard-first native Telegram client for Windows. Read
[ARCHITECTURE.md](docs/ARCHITECTURE.md) before starting a feature.

## Stack

- Rust 2021, MSRV 1.88; Tokio;
  grammers 0.12 (MTProto); Iced 0.14.0 (wgpu primary, tiny-skia fallback).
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
- TDLib calls are typed `tdlib_rs` functions only — never raw JSON strings.
  Check [docs/tdlib-cookbook.md](docs/tdlib-cookbook.md) and the generated
  types before using a new call, and extend the cookbook in the same change.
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
   `cargo test --all` before each commit. Run `gitleaks protect --staged`
   after staging and `gitleaks git .` at delivery. Keep commits local.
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

## Feature gate

- No new feature slice while any High finding in [docs/AUDIT.md](docs/AUDIT.md) is open, unless the owner has marked it "deferred" in that file.
- Each slice: tests first, one commit, a [docs/PROGRESS.md](docs/PROGRESS.md) entry with a "Manual-pending" line listing what the owner must check live.
- The agent never picks the next slice; it takes the top item of [docs/BACKLOG.md](docs/BACKLOG.md) (owner-ordered).
- Slices touching tg-core, read state, session or the update stream are "risky": stop after the tests and wait for owner review of the diff.
