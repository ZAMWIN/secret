# AGENTS.md

tg-rs is a keyboard-first native Telegram client for Windows. Read
[ARCHITECTURE.md](ARCHITECTURE.md) before starting a feature.

## Stack

- Rust 2021, MSRV 1.95; Tokio; grammers 0.12 (MTProto); Slint 1.19.1.
- `dotenvy` for environment config; `thiserror` in library modules, `anyhow`
  at boundaries; `tracing` for logs (network details at debug level only).
- Existing dependencies may be kept. New dependencies are limited to `chrono`
  (clock/std), `image` (PNG/JPEG/WebP), `arboard`, `rfd`, `serde`/`serde_json`,
  `rand`, and Windows-gated `windows` (shell/COM/GDI/window/process APIs).
  Slint renderer/backend/image features may change without changing its version.

## Architecture

- `src/tg/`: protocol adapter and async event stream. Keep grammers and
  session/peer conversion here. Preserve proxy behavior and the session format.
- `src/app/`: one worker owns and writes the `Store`; UI actions, protocol
  events and job results enter via Tokio mpsc. Emit snapshots and deltas;
  prioritize queued UI actions. Never hold a store lock across an await.
- `src/ui/` and `ui/`: Slint rendering and action emission. No grammers,
  async network calls, file decoding, or blocking file operations in callbacks.
- Test app workflows with `MockTg`. Preferences and drafts belong in atomically
  replaced JSON under `dirs::data_dir()/tg-rs/`, separate from the session.

## Verification and security

1. Write a regression test before implementing new logic. Each new module needs
   a doc comment and at least one test. Aim for files of about 150 lines.
2. No `unwrap()`, `expect()`, `panic!()`, `todo!()` or `unimplemented!()` in
   runtime code; return errors and handle expected failure paths.
3. Run `cargo fmt --all`, `cargo fmt --all -- --check`,
   `cargo clippy --all-targets --all-features -- -D warnings`, and
   `cargo test --all` before each commit. Run `gitleaks protect --staged` after
   staging and `gitleaks git .` at delivery. Keep commits local.
4. Never read `.env*` or real session files. Credentials come from runtime
   dotenvy/environment, never from code, tests or logs. Do not exercise real
   Telegram accounts in automated checks. Use fixtures and in-process mocks.
5. Keep `reference/` read-only. GPLv3 ports cite the upstream path and function
   in the source and [PORTING.md](PORTING.md).
6. Keep `SqliteSession`; protect it with mode `0600` on Unix. Preserve grammers
   `stream_updates` and session persistence for pts/qts/seq and gap recovery.
   Respect `FLOOD_WAIT` and use grammers SRP for two-factor login.
7. Record stage evidence in [PROGRESS.md](PROGRESS.md) and design trade-offs in
   [DECISIONS.md](docs/decisions/DECISIONS.md). Mark live checks Manual-pending.
