# ADR 0003: Keep the bounded Tantivy integration during migration

- Status: accepted, 2026-11-28.

`src/tg/local_index.rs` indexes loaded, accepted messages and supports text
updates, per-peer search and deletion. `src/app/requests.rs` runs these calls
on `spawn_blocking`; the index round-trip tests run without Telegram. Retain
the existing code and dependency during migration. Alternatives were removing
it now in favor of cache scans, or expanding it into a persistent index.

The baseline searches indexed results first and calls the server only if it
finds none. It misses unhandled live edits/deletes and can mask server-only
matches. S7 still needs to reconcile local and server results; do not expand
the index to persistence or increase its memory budget.
