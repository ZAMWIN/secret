# Backlog

The agent takes the top open item from this file. Order is owner-ordered and
must not be reshuffled by the agent. Statuses describe the last verified state;
only the owner marks an item "deferred" or "done" in [AUDIT.md](AUDIT.md) or here.
Process levels follow [AGENTS.md](../AGENTS.md): trivial (UI-only), normal
(tests first), risky (tg-core, read state, session or the update stream — owner
reviews the diff after the tests).

## Owner-directed

- **Launch performance and a startup budget (owner direction 2026-12-16,
  recorded)** — the owner reports that opening the client feels slower than
  the original Telegram Desktop; a friend's benchmark named "2 s from
  spawning the binary". Measured so far on the release build, process
  start → visible client window, `--mock`: 986 ms on the first launch of a
  fresh copy, 416–431 ms warm. The window is not the slow part; the
  real-mode wait after it is not instrumented yet. Order proposed by the
  agent, owner confirms; statuses follow the last verified run.
  1. **LP-1 — launch harness and metric** — normal — a repeatable
     `tools/measure-launch.ps1` (cold/warm, N runs, spawn → first client
     window, table output) plus the metric's definition in
     [MEMORY.md](MEMORY.md) vocabulary; tool only, no runtime code.
  2. **LP-2 — startup phase marks** — normal — opt-in `TG_RS_PERF=1` marks
     through the maintained `tg_core::perf` seam: window shown, worker
     ready, first dialogs, first history; one owner real-mode run gives
     the split between UI, `tdjson` start and TDLib.
  3. **LP-3 — release profile** — normal — `strip = true` + `lto = "fat"`
     with `panic = "unwind"` kept (`abort` stays rejected,
     [DECISIONS.md](decisions/DECISIONS.md) §«Release startup experiment»);
     compare cold/warm launch and binary size before it ships.
  4. **LP-4 — dialog cache** — risky — persist a bounded dialog snapshot
     and hydrate the list before TDLib answers, then reconcile; the file
     follows the versioned/atomic JSON rules and is dropped on logout.
  5. **LP-5 — lazy `tdjson` start** — normal — only if LP-2 shows the DLL
     load dominating: overlap client start with renderer initialization
     instead of adding another thread.

- **Design port track (owner direction 2026-12-13, recorded)** —
  module-by-module port from the tdesktop originals under our Iced
  architecture (plan: DESIGN.md §«Corrected port plan»; order and
  status: ROADMAP.md). Tracks 0–3 and Track 4 light theme + tray
  phase 2 are implemented; live verification items T14–T19 were
  added to MANUAL_TESTS.md. This note does not change any item
  order or status below — the owner marks those.

- **T0 - TDLib migration** (ADR 0009/0010) - risky - In progress. `crates/td-core`
  has the tdjson update loop, sign-in driver and proxy; `TdTg` covers the whole
  `TgClient` boundary and **TDLib is the default backend** (`TG_BACKEND=grammers`
  selects the frozen escape hatch). Remaining: owner live verification, the
  after-scroll memory sample against the settled ≤200 MB budget
  (owner 2026-12-12, see [MEMORY.md](MEMORY.md) §0), then
  removing grammers after the ADR 0010 gate. Audit findings below still gate
  unrelated feature slices.

- **v0.1 finish order** (owner-approved 2026-12-11) - the agent works this
  list top to bottom; see the same list with exit criteria in
  [ROADMAP.md](ROADMAP.md): 0 crash/avatar fix, 1 STOR-2 storage cap,
  2 PACK-1 release packaging, 3 UI parity pass (menu drawer, folder
  badges, emoji/GIF panel), 4 reaction picker (RX-4), 5 read-only text
  selection, 6 JumpTo anchoring, 7 About/diagnostics screen,
  8 notifications/tray (ADR first), 9 keyboard-navigation audit,
  10 audit hygiene (A10, A13–A17, A19–A22).

- **Live-smoke debt** (owner-run, mutating checks only in Saved Messages):
  login all routes; folders/order/pin; history both directions + Latest;
  send/reply-quote/react/forward; logout→relogin; launch-to-dialogs ≤30 s;
  memory after scrolling (budget ≤200 MB Private Working Set — see the
  canonical metric/scenario in [MEMORY.md](MEMORY.md) §0; sample Manual-pending);
  photo/lightbox/sticker/voice/video opening; mute on an empty chat;
  file send; network drop 30 s → reconnect + visible offline state.
  Blocks the ADR 0010 grammers retirement (gate numbers in PROGRESS.md).

- **Graphics API selection** (owner direction 2026-12-28) — add the
  [two settings](ROADMAP.md#graphics-api-selection) on Windows and Linux,
  report the active adapter and recover from an unavailable API. Required
  [before Linux release](MVP.md#linux-graphics). Owner requested this slice
  ahead of further multimedia work.

## Audit findings — owner-ordered High group

1. **A01 — read cursor can move backwards** — risky — **Closed 2026-12-10
   (owner re-audit).** Fixed in `6b0c74d`; see resolutions in
   [AUDIT.md](AUDIT.md).
2. **A02 — read errors discarded; badge clears without server receipt** — risky —
   **Closed in code 2026-12-10** (`2777beb`): `ChatRead` is emitted only
   after server confirmation, a failed read restores the badge and retries
   its target exactly once. Manual-pending: live read receipts. Note:
   `MarkRead` for a chat with no loaded messages has no target to confirm,
   so its badge no longer clears locally.
3. **A04 — persisted JSON has no version or struct defaults** — normal —
   **Closed 2026-12-10 (owner re-audit).** Versioned files with struct-level
   defaults, legacy-shape loading and `.invalid` preservation in
   `crates/tg-app/src/persist.rs`, with tests.
4. **A06 — intents can target the wrong chat** — normal — **Closed
   2026-12-10 (owner re-audit).** All intents are chat-qualified at
   production and validated against the captured chat.
5. **A07 — RPC 406 shown to the user** — risky — **Closed in code
   2026-12-10** (`0b5f736`, `6fe1fe9`): typed suppression for both adapters
   (grammers `InvocationError`, TDLib `TdError`) at every worker path and
   the shell connect paths. Manual-pending: a live 406 delivery was never
   exercised.
6. **A08 — absolute paths in debug logs** — risky — **Closed in code
   2026-12-11** (`f351df3`): `tg_core::tg::errors::sanitize_error_text`
   redacts Windows/UNC/Unix absolute paths (including spaced segments,
   URLs untouched) and the worker sanitizes every user-facing error
   string (toasts, status, login and bootstrap errors, photo failures).
   Earlier vectors (download/startup paths, duplicate `eprintln` sinks)
   were closed in `6fe1fe9`.
7. **A09 — banner prints `TG_MT_PROXY_ADDR` verbatim** — normal — **Closed
   2026-12-10 (owner re-audit).** The banner prints only a parsed host:port
   or `invalid`, with redaction tests in `crates/tg-app/src/startup.rs`.

## Next audit finding

8. **A05 — no selection epoch or cancellation** — normal — **Closed in code
   2026-12-11:** `Delta::Query`/`Delta::Search` carry monotonic query and
   selection epochs (assigned by the shell, bumped on selection), the worker
   rechecks both after every search await and suppresses stale errors, and
   `State` drops stale results including the A→B→A case. Covered by the
   state epoch tests and the shell debounce test.

## ROADMAP slices

9. **S0–S12 — Phase A** — normal — Recorded complete in
   [PROGRESS.md](PROGRESS.md); not re-verified during this docs-only steer.
10. **Phase B — animated stickers, voice notes, video messages** — risky — Open.
    Gate on the v0.2 memory budget in [MVP.md](MVP.md); each kind stays lazy.
11. **Phase B stretch — lightbox zoom, multi-forward, mute, partial text
    selection** — trivial/normal — Mostly landed 2026-12-11: lightbox
    zoom (`064e642`), multi-target forward (`f5b864a`), chat mute
    (`9f1386f`). Read-only selection overlay landed 2026-12-13
    (FINISH-1 item 5); inline selectable text remains future work.
12. **Phase C — multi-account, secret chats, calls, i18n, WASM plugins, expanded
    Vim mode, theme editor** — risky — Open, v0.3 and later. (Light theme
    landed 2026-12-13 via the design port track; removed from this list.)
13. **IDEAS post-MVP backlog** — trivial/normal — Open; items and sources are in
    [IDEAS.md](IDEAS.md). No new items added here.

## Reactions follow-up (owner review of commit `99a3d17`)

14. **RX-1 — unknown reaction kinds** — normal — **Closed 2026-12-10.**
    Both adapters skip non-emoji kinds via `filter_map` (no panic, no
    placeholder); explicit tests exist for custom/paid kinds in tg-core and
    TDLib mapping (`unknown_reaction_kinds_are_skipped`,
    `paid_and_custom_kinds_between_emojis_are_skipped_preserving_order`).
    Custom/paid reactions are intentionally not rendered yet.
15. **RX-2 — reactions event is a snapshot** — normal — **Closed
    2026-12-10.** `Delta::Reactions` replaces wholesale; order is the
    server list order as-is. Tests cover replacement, repeat-application
    order stability, and snapshots for missing messages being dropped.
16. **RX-3 — optimistic send with rollback** — normal — **Closed
    (stale item).** Rollback exists: a failed `react` restores the previous
    snapshot and toasts; covered by
    `a_failed_reaction_rolls_back_the_optimistic_chip`.
17. **RX-4 — restricted reaction sets** — risky — Implemented in code
    (FINISH-1 item 4): picker prechecks `getMessageAvailableReactions`
    via `td_core::call`; rejection rolls back with a toast (RX-3). Live
    error codes remain Manual-pending.

## Unverified during STEER-1

- PORTING.md has no search entry; the tdesktop sources keep chat-list search
  (`dialogs/dialogs_search_*`) separate from in-chat search compose
  (`history/view/controls/history_view_compose_search.*`). Whether the merged
  Ctrl+F surface in this client is a faithful port is unverified; RX/A05 work
  should settle it.
- Live RSS measurements with one chat open now exist (idle cold-start,
  2026-12-11 — see [MEMORY.md](MEMORY.md) §4); the **after-scroll** sample is
  still Manual-pending. The v0.1 memory budget itself is settled
  (≤200 MB Private Working Set after-scroll, [MVP.md](MVP.md) §3); only
  the sample is outstanding.
- Proposed (agent), awaiting owner: settle the search-fidelity question
  above (merged Ctrl+F surface vs tdesktop's split search) as part of the
  UI-parity slice — recorded in PORTING.md as “port fidelity unverified”;
  no backlog order change is proposed.
