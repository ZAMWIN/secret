# Architecture

## Workspace

| Crate | Responsibility |
| --- | --- |
| `crates/layout-core` | Pure wrapping, bubble geometry and dialog/bubble date labels. No dependencies. |
| `crates/tg-core` | **Frozen** grammers adapter (escape hatch, ADR 0010), `SqliteSession`, update stream, proxy bridge, pure text/date helpers. Parts still used by the TDLib path (proxy bridge, perf, pixel decode) stay maintained. |
| `crates/td-core` | TDLib transport only (ADR 0009): the `tdjson` client, update fan-out, sign-in driver, pinned-version gate, and `call` panic containment. No protocol mapping, no UI types. |
| `crates/tg-app` | `UserAction`, `Delta`, `State`, `TgClient`, `MockTg`, single-writer `Worker`, persistence. |
| `crates/tg-ui` | Iced shell: theme tokens (dark/day), controls, rail, sidebar, chat feed, composer, subscription bridge, tray. Tinted original icons load from `assets/icons-td/` (generated, see port plan in DESIGN.md). |
| root `tg-rs` | Thin binary wrapper around `tg_ui::shell::run()`; Slint legacy removed at S12. |

## Desktop data flow

`crates/td-core` owns the protocol connection and sign-in (ADR 0009);
`crates/tg-core` is the **frozen grammers escape hatch** (ADR 0010):
`TG_BACKEND=grammers` selects it, TDLib is the default, and it retires only
after the ADR 0010 live-smoke gate. The TDLib protocol calls and update
translation live in the `tg-app` adapter (`td_real`/`td_live`/`td_markup`);
`tdlib_rs` types stay inside those three modules. This is asymmetric with
the grammers path, where plain `*Info` snapshots come from `tg-core`, but
the seam for Worker/UI is the same `TgClient` trait.

1. An Iced view emits a `UserAction` into an unbounded Tokio channel. The
   `Subscription::run` bridge forwards it to the worker (ADR 0005).
2. `Worker::run` owns the only mutable `State`. A biased `tokio::select!`
   drains queued actions before `LiveEvent`s from the protocol stream; no lock
   is held across an await.
3. Each change becomes an immutable `Delta`. The shell applies it to its own
   `State` clone and re-renders. Lists receive row-level deltas, not full model
   replacements.
4. The grammers adapter (frozen) translates TL objects into plain
   snapshots and keeps `stream_updates`, pts/qts/seq persistence, SRP and
   the proxy bridge inside `tg-core`. For TDLib, `TdTg` in `tg-app` does
   the same translation over the `td-core` transport. The mock adapter
   performs the same trait with in-process data.

## Update fan-out and ordering (TDLib path)

- Send acknowledgement: `TdTg::send` registers `local id -> random_id` in
  the bridge ack registry; `updateMessageSendSucceeded/Failed` map back
  through it. An early-ack buffer (cap 64, TTL 10 s) covers a
  succeeded-event that arrives before the `sendMessage` response registers.
- Deleted-message tombstones are bounded per chat (512) so delayed edit
  refetches and stale history pages cannot resurrect deleted rows.
- Dialog order is the server `ChatPosition.order` (descending, chat id
  tiebreak); the archive is its own list, never merged into main order.
- `openChat`/`closeChat` are paired on history loads (previous chat closed
  before the new one opens).
- Broadcast lag is logged and recovered by refetching the open chat, not
  by pts-style math.
- Search results are relevance-bound by query epoch and selection epoch;
  stale results (including A→B→A) are dropped.

## Renderer invariants

- tiny-skia is the default renderer (ADR 0011); wgpu is opt-in.
- Image kinds render **only from decoded rasters**, never from undecoded
  file-path handles — tiny-skia panics (“Image should be allocated”) on
  undecodable handles. Media is decoded off the UI path in the bridge/
  worker seam.
- tiny-skia ignores image `border_radius`; avatars get a software circular
  alpha mask instead.
- `pixels::decode` rejects zero-size results.

## Error model

- TDLib errors are typed (`TdError` with code/message); server error 406
  is suppressed on every user-facing path (`is_ignored_error`).
- User-facing error text passes `sanitize_error_text` (absolute paths
  redacted, A08). Internal logs use error classes only — no paths or ids
  (path/id details stay out of logs; see STATUS.md A10, still open).

## Persistence and constraints

- The grammers SQLite session, authentication, peer access and update
  counters stay with the frozen grammers path. Never store preferences in
  the session file.
- TDLib data lives under `dirs::data_dir()/tg-rs/tdlib` (`db/` + `files/`)
  with `database_encryption_key = ""` — plaintext at rest, an accepted owner
  decision for this personal client.
- JSON settings, drafts and window geometry use same-directory temporary files
  and atomic replacement under `dirs::data_dir()/tg-rs/`. Panel geometry is a
  separate TOML file (`config.toml`), defaulting to the tdesktop preset.
- The open history holds at most 500 rows; the sidebar caches at most 1,000
  dialogs. The **200 MiB bound applies only to the frozen grammers cache**
  (`tg-rs/media`, `DISK_LIMIT` 200 MiB / `COMPLETED_LIMIT` 152 MiB). The
  TDLib `files/` directory is governed by the persisted `storage_limit`
  preference and `storage_plan` (default 1 GiB cap, TTL 14 days, immunity
  3600 s, periodic `optimizeStorage`); empty file-type filters spare
  thumbnails/profile photos/stickers/wallpapers, so `files/` can exceed
  the cap between runs — that is the policy, not a violation. See
  [STORAGE.md](STORAGE.md). Decoded images are bounded by size class and
  row caps.
- Automated tests use fixtures or the in-process mock only. Live account
  checks are Manual-pending in [MANUAL_TESTS.md](MANUAL_TESTS.md).

## Unsafe code

The workspace's unsafe blocks are Windows-gated and currently live in
[`links.rs`](../crates/tg-ui/src/links.rs),
[`mem.rs`](../crates/tg-ui/src/mem.rs),
[`taskbar.rs`](../crates/tg-ui/src/taskbar.rs) and
[`tray.rs`](../crates/tg-ui/src/tray.rs) (ADR 0012 phase 2: hidden
message-only window thread, DIB icon, `Shell_NotifyIconW`). Every
unsafe block needs a `// SAFETY:` comment explaining why the call's
requirements are met.
Inventory detail is in [AUDIT.md](AUDIT.md) (A12 closed; A22 stale-rustdoc
claim still open).

OWNER DECISION (open): Consolidate these calls into a single `windows`
module later? Not decided by agents.
