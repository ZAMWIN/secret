# Architecture

## Layers
1. Protocol layer (`src/tg/`) wraps grammers-client and exposes `TgClient`
   with async methods: `login`, `list_dialogs`, `history`, `send_text`.
2. State layer (`src/app.rs`) owns `AppState`, the `TgClient`, the dialog cache
   and the current chat id. It mutates state from protocol events only.
3. UI layer (`src/ui/`) uses Slint. It renders an `AppState` snapshot and emits
   `UserAction` over a channel. No async and no network calls here.

## Data flow
- UI click -> `UserAction` -> mpsc -> `app::event_loop` -> `TgClient` call.
- `TgClient` update -> mpsc -> `app::event_loop` -> mutate `AppState` -> UI refresh.
- `AppState` is shared as `Arc<RwLock<_>>`; only `src/tg/` writes to it.

## MVP scope (in order)
1. Phone login + 2FA, session persisted before the update loop starts.
2. Dialog list (read-only).
3. Open chat, load last 50 messages, render text only.
4. Send a plain-text message.
5. Live new-message updates for the open chat.

Out of scope until the MVP works: media, stickers, calls, secret chats, folders.

## Risks and mitigations
- Update gaps (pts/qts/seq): call `updates.getDifference`.
- FLOOD_WAIT: exponential backoff, never hammer the server.
- Credentials: environment only, never logged or committed.

## References
- Study notes: [docs/research/tdesktop-notes.md](docs/research/tdesktop-notes.md)
  (Telegram Desktop + grammers, read-only reference clones under `reference/`).
- Dialogs are sorted by last-message date with pinned chats as a separate
  priority, following `dialogs/dialogs_entry.cpp`.
- Sending uses an optimistic local message keyed by `random_id`, then replaces
  the local id with the server id, as in `apiwrap.cpp` / `api_updates.cpp`.
- History is paged upwards by `min_msg_id` with loaded-at-top/bottom flags,
  following `history/history_widget.cpp`.
- grammers exposes `Client::stream_updates`; its `UpdateStream` tracks pts/qts/seq
  and does auto-call `updates.getDifference` on gaps internally
  (`grammers-client/src/client/updates.rs:139,154-156`). We must persist the
  session and peers before starting it, and consume the stream rather than the
  raw update channel. Reference: docs/research/tdesktop-notes.md, section
  'grammers verification (2026-11-26)'.
- 2FA uses grammers' SRP helper; no local crypto, no Qt/rpl patterns.

