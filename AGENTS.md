# AGENTS.md

## What this project is
A lightweight native desktop Telegram client written in Rust.
Goal: fast, low-memory, keyboard-first. Not a 1:1 clone of Telegram Desktop.

## Stack (do not change without asking)
- Language: Rust 2021, MSRV 1.75
- Async runtime: tokio
- Telegram protocol: grammers-client (pure Rust MTProto, no TDLib)
- UI: Slint (decided; do not switch to Tauri/Electron/egui)
- Config/secrets: .env via dotenvy
- Errors: thiserror in library modules, anyhow at boundaries
- Logging: tracing + tracing-subscriber

## Non-negotiable rules
1. Never hardcode API credentials. Read TG_API_ID / TG_API_HASH from env.
2. Never block the UI thread. Network in tokio tasks, UI via channels.
3. Never log secrets. Network logs at debug level only.
4. Session storage goes under dirs::data_dir()/tg-rs/. Never commit it.
5. Every new module needs doc comments and at least one test.
6. Do not add a dependency without asking first.
7. Do not generate more than ~150 lines per file without justification. Split.

## Architecture invariants
- src/tg/ owns all Telegram protocol logic. UI never calls grammers directly.
- src/ui/ owns all Slint code. Receives AppEvent, emits UserAction.
- Communication: tokio::sync::mpsc channels.
- AppState lives in Arc<RwLock<_>>, mutated only by src/tg/.
- Read ARCHITECTURE.md before starting a new feature.

## How to work
- Small steps: one function or one test at a time.
- For each new piece of logic: write a test first, then implementation.
- Commit style: feat(tg): ..., fix(ui): ..., chore: ..., docs: ...

## Known traps
- MTProto updates: track pts/qts/seq. On gap -> updates.getDifference.
- FLOOD_WAIT must be handled with backoff; do not hammer the server.
- 2FA password login uses SRP; use grammers helper, do not reimplement crypto.
- Session must be persisted before first update loop starts. Use SqliteSession
  (not MemorySession) with a 0600 file on Unix; it persists pts/qts/seq itself.
- Use Client::stream_updates, not raw mpsc, for gap-safe updates. SqliteSession
  persists pts/qts/seq automatically.

## Security invariants
- .env files are blocked by envsitter-guard; never attempt to read them.
- Pre-commit hook runs gitleaks protect --staged; commits with secrets fail.
- Run `gitleaks git .` before pushing anywhere.
