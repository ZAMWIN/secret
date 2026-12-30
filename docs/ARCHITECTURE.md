# Architecture

## Workspace

| Crate | Responsibility |
| --- | --- |
| `crates/layout-core` | Pure wrapping, bubble geometry and dialog/bubble date labels. No dependencies. |
| `crates/tg-core` | **Frozen** grammers adapter (escape hatch, ADR 0010), `SqliteSession`, update stream, proxy bridge, pure text/date helpers. Parts still used by the TDLib path (proxy bridge, perf, pixel decode) stay maintained. |
| `crates/td-core` | TDLib transport only (ADR 0009): the `tdjson` client, update fan-out, sign-in driver, pinned-version gate, and `call` panic containment. No protocol mapping, no UI types. |
| `crates/tg-app` | `UserAction`, `Delta`, `State`, `TgClient`, `MockTg`, single-writer `Worker`, persistence. |
| `crates/tg-ui` | Iced shell: theme tokens (dark/day), controls, rail, sidebar, chat feed, composer, subscription bridge, tray. Tinted original icons load from `assets/icons-td/` (generated, see port plan in DESIGN.md). |
| root `tg-rs` | Thin binary wrapper around `tg_ui::shell::run()`. The root build script consumes `td-core` metadata for the [Linux executable RUNPATH](decisions/DECISIONS.md#linux-debug-launch-2026-12-30). |

The vendored tdlib-rs is loaded via `[patch.crates-io]`; its current
state (pin, version metadata, patches, regen pin) is single-sourced in
[TDLIB_RS_VENDOR.md](TDLIB_RS_VENDOR.md) (patch list:
[../vendor/README.md](../vendor/README.md); older TDLIB_RS_REVIEW is
historical). It is a separate workspace root, not a workspace member.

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
   `Subscription::run` bridge forwards it to the worker (ADR 0005). On
   connection, the shell queues download and storage preferences before
   bootstrap so the first history request respects the saved policy. The live
   receiver is already subscribed. The worker waits for the shell to finish
   enqueuing these actions before handling an early dialog page.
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

- Send acknowledgement: the bridge publishes `SendRegistered` before a
  terminal result can consume the `(chat, local id) -> random_id` mapping.
  The early-ack buffer (cap 64, TTL 10 s) covers success or failure before
  registration. The worker [reconciles outgoing copies](decisions/DECISIONS.md#outgoing-message-identity-2026-12-29)
  before publishing feed deltas.
- Deleted-message tombstones are bounded per chat (512) so delayed edit
  refetches and stale history pages cannot resurrect deleted rows.
- Dialog order is the server `ChatPosition.order` (descending, chat id
  tiebreak); the archive is its own list, never merged into main order.
- `openChat`/`closeChat` are paired on history loads (previous chat closed
  before the new one opens).
- Broadcast lag is logged and recovered by refetching dialogs, folders
  and the open chat (`recover_after_lag`), not by pts-style math. The
  td-core layer surfaces its own lag as `Err(Lagged)` (never a silent
  skip); the bridge forwards it as `LiveEvent::Resync` so both buffer
  layers trigger the same recovery.
- Search results are relevance-bound by query epoch and selection epoch;
  stale results (including A→B→A) are dropped.
- A file completion claims its waiting rows under the pending-download lock.
  Decoding runs off the update loop after releasing the lock. Preview rows
  in the batch share one raster; see [download routing](tdlib-cookbook.md#files-and-cache).

## Renderer invariants

- tiny-skia is the default renderer (ADR 0011); wgpu is opt-in.
- [API selection](ROADMAP.md#graphics-api-selection) lives in `tg-ui/src/graphics.rs`.
  An explicit `ICED_BACKEND` owns the full renderer list and bypasses saved
  graphics settings. Otherwise a saved wgpu preference requests `wgpu,tiny-skia`
  and respects `WGPU_BACKEND`. Older preferences retain their renderer with API
  Auto. The window-open task reads Iced's actual compositor for diagnostics.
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
  (path/id details stay out of logs; A10 closed in code 2026-12-12, see
  STATUS.md).

## Persistence and constraints

- The grammers SQLite session, authentication, peer access and update
  counters stay with the frozen grammers path. Never store preferences in
  the session file.
- TDLib data lives under `dirs::data_dir()/tg-rs/tdlib` (`db/` + `files/`)
  with `database_encryption_key = ""` — plaintext at rest, an accepted owner
  decision for this personal client. With `TG_TD_USE_TEST_DC=1` (exact) the
  tree is `tdlib-test/` instead, the banner shows `dc=test`, and
  `td_real::connect` hard-bails unless the resolved path is a test path
  (`startup::tdlib_path_is_test`); grammers + test-DC is a named startup
  error. Directory sizes are measured via `startup::tdlib_leaf_dir` on the
  already-resolved `tg-rs` dir so the path is never doubled.
- JSON settings, drafts and window geometry use same-directory temporary files
  and atomic replacement under `dirs::data_dir()/tg-rs/`. Panel geometry is a
  separate TOML file (`config.toml`), defaulting to the tdesktop preset.
- The open history holds at most 500 rows; the sidebar caches at most 1,000
  dialogs. The **200 MiB bound applies only to the frozen grammers cache**
  (`tg-rs/media`, `DISK_LIMIT` 200 MiB / `COMPLETED_LIMIT` 152 MiB). The
  TDLib `files/` directory is governed by the persisted `storage_limit`
  preference and `storage_plan`. The worker serializes estimates, automatic
  cleanup and manual clears. Recent and exempt files can keep total usage
  above the target even after a sweep. See
  [STORAGE.md](STORAGE.md). Decoded images have size classes and row caps.
  Settled feed previews also share a [byte budget](decisions/DECISIONS.md#feed-preview-budget-2026-12-31)
  across histories. Both snapshots apply the same visible-row touches and evictions.
- Automated tests use fixtures or the in-process mock only. Live account
  checks stay Manual-pending until the owner reports results in the
  [verification journal](PROGRESS.md).

## Unsafe code

The workspace's unsafe blocks are Windows-gated and currently live in
[`console.rs`](../crates/tg-ui/src/console.rs) (in a release build, hide the
console window the client owns alone),
[`proxy.rs`](../crates/tg-app/src/proxy.rs) (WinHTTP system proxy lookup),
[`links.rs`](../crates/tg-ui/src/links.rs),
[`mem.rs`](../crates/tg-ui/src/mem.rs),
[`taskbar.rs`](../crates/tg-ui/src/taskbar.rs) and
[`tray.rs`](../crates/tg-ui/src/tray.rs) (ADR 0012 phase 2: hidden
message-only window thread, DIB icon, `Shell_NotifyIconW`). Every
unsafe block needs a `// SAFETY:` comment explaining why the call's
requirements are met.
Inventory detail is in [AUDIT.md](AUDIT.md) (A12 closed; A22 stale-rustdoc
claim closed in code 2026-12-12 — `mem.rs` rustdoc no longer claims the
only unsafe; see STATUS.md).

OWNER DECISION (open): Consolidate these calls into a single `windows`
module later? Deferred 2026-12-12; the tray slice added surface at the
same per-file pattern. Candidate for revisit — not decided by agents.

## Invariants (verified in code, 2026-12-13)

- **Live bridge subscribe:** `LiveBridge::spawn` takes the td-core
  subscription synchronously before spawning the forwarding task (the
  broadcast has no replay); TdTg bootstraps folder waits 5 s. A deferred
  subscribe loses the post-authorization `updateChatFolders` burst on
  fast session restore.
- **Broadcast lag recovery & event-applied dialog state:** both
  buffers are 8192 (sized for a full startup sync burst; owner log
  2026-12-13 showed 833 skipped at 256). The bridge loop never awaits
  RPC/decode inline (`NewMessage`, send-failed fallback and file
  finish run off-loop), so it keeps draining td-core at wire speed.
  Dialog state comes from the update payloads themselves
  (`updateChatPosition` order/pin/list, `updateChatLastMessage`
  preview+positions, `updateChatReadInbox` unread, `updateNewChat`,
  list added/removed) applied straight to State — never inferred
  from message arrival and never re-read via `getChat` mid-sync
  (T20 redesign 2026-12-14; the earlier order-bump/coalesced-upsert
  heuristics are gone). td-core `UpdateStream::recv` returns
  `Err(Lagged)` once instead of skipping silently; the bridge emits
  `LiveEvent::Resync`; the Worker's lag recovery refetches dialogs +
  folders + the open chat's newest page as the reserve path (owner
  live confirmation Manual-pending). Read requests through
  `td_core::call` are time-bounded (30 s) so one unanswered tdjson
  call cannot wedge the serial worker; mutating calls use
  `td_core::call_mutating` without a clock.
- **Theme:** the active theme is thread-local (`set_active_theme`);
  toggling bumps `feed_revision` so the cached feed window rebuilds with
  the new palette. Day `chat_bg` is a flat pixel — no wallpaper.
- **Icons:** [editable sources](../assets/app-icons/README.md) supply embedded
  SVGs and the generated `assets/icons-td/` PNGs. Each PNG variant shares one
  `Handle::from_bytes` ID across redraws. The generator preserves transparent
  masks and uses luminance for opaque tdesktop sources (>90% opaque).
- **Tray:** a dedicated message-only window thread owns the icon;
  clicks bridge via tokio mpsc into the shell (`TrayClicked`
  unminimizes). Install only in real mode outside tests;
  `show_tray_icon` preference installs/removes live; balloons skip
  muted chats and the focused selected chat. The subscription survives
  toggles. Release the icon on final close after pending saves finish
  ([ADR 0012](adr/0012-notifications-tray-start-minimized.md)).
- **QR sign-in:** the authentication link renders only as a QR image —
  never logged, never shown as text; the back path goes through Logout.
- **Pinned messages:** pinned tdjson 1.8.61 has no live pin-update
  variant — other clients' pin changes surface on next select;
  dismissing the bar is session-local.
- **Proxy/folders/destructive:** credentials never enter `ProxyInfo`
  and form secrets are cleared after submit; account-mutating folder
  and chat operations sit behind confirm modals; live verification of
  mutating paths starts on the test DC.
- **Proxy readiness:** only TDLib `Ready` confirms a connection. Server
  pings measure reachability. Recovery can select another registered
  server only in custom mode with auto-switch enabled. Each database
  has separate proxy preferences.
