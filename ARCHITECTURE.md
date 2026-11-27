# Architecture

## Desktop data flow

1. Slint emits `UserAction` over Tokio mpsc. A single application event loop
   owns the store (`AppState`) and gives queued UI actions priority over live
   events. No other task can mutate the store.
2. `src/tg/` owns protocol conversion. Text sends and sign-out share a
   `TgClient` contract with the in-process `MockTg`; the real adapter uses the
   current selected peer capability on each send and drives the full update
   stream. The remaining operations use the typed `src/tg/` request functions.
3. Protocol updates and background results return via Tokio channels and
   `JoinSet`s. A reconnect job returns a new session for the worker to install.
   History requests are tagged with their peer, so live sidebar reordering
   cannot attach a history snapshot to the wrong row. Initial dialog loading,
   some commands and index commits are still awaited by the worker.
4. `src/ui/` applies snapshots and row deltas to Slint models. Network and
   filesystem access and raster decoding run outside the UI thread.

The [migration ADR](docs/adr/0002-ui-app-rewrite.md) documents the temporary
parallel core and its consolidation. See the [feature matrix](docs/FEATURES.md)
for offline coverage and live checks.

## Persistence and constraints

- grammers `SqliteSession` preserves authentication, peer access and update
  counters. `Client::stream_updates` provides gap recovery. Keep the existing
  session path and proxy transport; keep SRP inside grammers.
- JSON settings and drafts use same-directory temporary files and atomic
  replacement. Never use the session file to store application preferences.
- The open history holds up to 500 rows; the sidebar caches up to 1,000
  dialogs. The managed 200 MiB disk cache reserves space for in-flight files.
  Decoded output is bounded by size classes, row caps and queue slots; see
  [the final report](FINAL_REPORT.md) for measurements and exclusions.
- Tests use fixtures or an in-memory protocol implementation. Live smoke
  tests are performed explicitly by the account owner.
