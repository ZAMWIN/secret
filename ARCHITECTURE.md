# Architecture

## Runtime and migration

The current executable uses the original Slint window and worker. At the S0
baseline, `src/app.rs` owns the worker plus the dialog, history and session
state; background reconnect shares the session through `Arc<RwLock<_>>`.
`src/ui/` consumes `AppEvent` updates and emits `UserAction` on Tokio channels.
`src/tg/` wraps grammers but some of its native types still reach the worker.

[ADR 0002](docs/adr/0002-ui-app-rewrite.md) defines the migration. Each new
workflow must be usable and offline-testable before the legacy path is removed.
The [feature matrix](docs/FEATURES.md) records what is actually available.

The feature-gated core lives in `src/app/v2/` and `src/tg/transport/`. It
currently supports in-memory history snapshots and text-send deltas. It can
be exercised on its own using `cargo test --features v2 --lib`.

## Target data flow

1. Slint emits `UserAction` over Tokio mpsc. A single application event loop
   owns the `Store` and gives queued UI actions priority over live events.
2. The worker runs RPCs via an async `TgClient` boundary. Implementations are
   `RealTg` (grammers) and `MockTg` (in-memory fixtures); the Store never owns TL
   objects and has no lock held across an await.
3. Protocol stream events and completed background jobs return to the worker.
   It reconciles results against stable peer/message IDs and sends immutable
   snapshots on navigation and row deltas for incremental changes.
4. Slint renders snapshots, runs local presentation callbacks and updates
   models. Filesystem access, image decoding and network I/O are worker jobs.

## Persistence and constraints

- grammers `SqliteSession` preserves authentication, peer access and update
  counters. `Client::stream_updates` provides gap recovery. Keep the existing
  session path and proxy transport; keep SRP inside grammers.
- JSON settings and drafts use same-directory temporary files and atomic
  replacement. Never use the session file to store application preferences.
- History and dialog caches target 500 messages per chat and 1,000 dialogs.
  Media targets 200 MiB on disk and 64 MiB decoded in RAM. Measure RSS and
  startup against real target budgets before claiming performance.
- Tests use fixtures or an in-memory protocol implementation. Live smoke
  tests are performed explicitly by the account owner.
