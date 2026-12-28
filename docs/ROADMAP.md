# Roadmap

The single source of truth for readiness is [MVP.md](MVP.md): named releases
v0.1 (daily driver), v0.2 (media) and v0.3 and later, with their gates. This
file records slice history and item sources. Work is ordered by
[BACKLOG.md](BACKLOG.md), not by this file.

## Product direction

Aim for everyday Telegram Desktop coverage on Windows. A future Linux release
requires [graphics API selection](#graphics-api-selection). Track individual
workflows and gaps in the [feature comparison](FEATURE_PARITY.md). Keep
media and other expensive components lazy. Recheck the [memory budget](MVP.md#3-usability-and-resource-budgets)
with the relevant feature in use.

| Planning milestone | Scope |
| --- | --- |
| v0.1 | Daily use: messaging, navigation, recovery and live verification |
| v0.2 | In-app media: stickers, voice, round video, audio, video and GIFs |
| v0.3 | Compose and message tools: formatting, quotes, polls, albums and scheduling |
| v0.4 | Groups, channels, discussions, topics and moderation |
| v0.5 | Accounts, contacts, privacy, active sessions and security |
| v0.6 | Bots, Mini Apps, custom emoji, Premium, gifts and stories |
| v0.7 | Calls, group video and screen sharing |
| v0.8 | Languages, themes, shortcuts and preferences |
| v0.9 | Repeat the comparison against a named Desktop revision and review remaining gaps |
| v1.0 | Reliability, resource use, installer, updates and release verification |

These are planning targets. Release requirements stay in [MVP.md](MVP.md);
the older phases below record implementation history.

## Graphics API selection

**Planned for Windows and required for Linux.** Let users switch graphics
APIs in Settings when a driver causes rendering problems. Keep one Iced UI
and the existing tiny-skia and wgpu renderers. Linux has no release date yet.

1. **Renderer:** keep Auto (tiny-skia), tiny-skia and wgpu. Preserve existing
   preferences. Show the graphics API setting only when wgpu is selected.
2. **Graphics API:** offer the options below on supported builds. API Auto
   keeps the Windows DX12 policy and lets wgpu select on Linux. Save the
   choice separately and apply it on restart. Respect environment overrides.
3. **Diagnostics and recovery:** show the active renderer, API and adapter
   separately from the saved choice. If GPU initialization fails, recover
   with tiny-skia, explain the fallback and allow a new choice without a
   restart loop.

| Platform | Planned wgpu choices |
| --- | --- |
| Windows | Auto, Vulkan, DirectX 12, OpenGL (`gl`) |
| Linux | Auto, Vulkan, OpenGL (`gl`) |

Use the same scrolling, sticker and video scenarios to compare frame times
and input responsiveness across available APIs as playback lands. Keep
startup timing separate. See the [Linux release checks](MVP.md#linux-graphics)
and [current defaults](adr/0011-renderer-backend.md).

## Protocol decision (ADR 0009 → 0010/0011)

The owner chose TDLib as the protocol layer (ADR 0009, 2026-12-08), reached
from Rust through vendored `tdlib-rs` in `crates/td-core` (transport) with
the adapter in `tg-app`. ADR 0010 (accepted 2026-12-10) makes TDLib the
**sole development backend and the default**; grammers is a **frozen
escape hatch** (`TG_BACKEND=grammers`, fixes only) that retires only after
the ADR 0010 live-smoke gate passes — not “until parity” (parity is no
longer the gate; the numeric live-smoke gate is). ADR 0011 (2026-12-11)
makes tiny-skia the default renderer (≤150 MB keep-default rule; wgpu
opt-in). The interface stays English-only for now.

Live checks are done by the owner by running the client. Results and the
`Manual-pending` lines are recorded in [PROGRESS.md](PROGRESS.md), not in a
separate checklist. Automated gates remain
`cargo fmt --all -- --check`, strict Clippy, `cargo test --all` and rustdoc.

## Phase A — native Iced client (current)

| Stage | Slice | Exit criterion |
| --- | --- | --- |
| S0 | Foundation | Iced 0.14 pin, `slint-version` archive, GPLv3, skills/icons, regenerated docs and ADRs |
| S1 | Layout core + harness | Hidden harness green; workspace scaffold; layout-core extracted |
| S2 | App core v2 | Single-writer Worker, MockTg, action priority, optimistic send, `--mock` |
| S3 | Iced shell | Dark tokens, rail/icons, sidebar D1–D7, header, statuses, window/config persistence |
| S4 | Feed | Virtualisation, height cache, bubbles/entities/grouping/dates, anchored paging, 10k stress |
| S5 | Composer | Auto-grow, keyboard, optimistic send/edit/reply, drafts, typing, emoji |
| S6 | Menus and actions | Context menus, confirm delete, copy, forward picker, dialog actions |
| S7 | Organisation | Server folders, archive, pinned per folder, unread `(N)` and taskbar 9+ |
| S8 | Search | In-chat + global, debounce, merged results, jump/highlight |
| S9 | Media | Photo download/LRU/lightbox/upload, static stickers, emoji fallback |
| S10 | Profiles/settings/login | Profile panel, settings, font scale, clear cache, logout, GUI login |
| S11 | Performance | Bounded caches, 10k/1k stress, RSS report, before/after table |
| S12 | Delivery | Remove legacy Slint and flag, final scan, `MANUAL_TESTS.md`, `FINAL_REPORT.md`, clean tree |

## v0.1 finish list (owner-approved 2026-12-11)

The end line for v0.1 "daily driver" (see [MVP.md](MVP.md)). Work proceeds
top to bottom; [BACKLOG.md](BACKLOG.md) carries the same order.
Interface parity with the original Telegram Desktop screenshots supplied
by the owner (folder rail, main menu, emoji/sticker/GIF panel, dialog
rows) is part of the goal, not decoration.

0. Crash + square-avatar fix — **done** (`f250e2a`, recorded in PROGRESS):
   media renders only from decoded rasters (tiny-skia panics on bad image
   handles), avatars get a software circular mask.
1. STOR-2 — **done** (recorded in PROGRESS): cap the TDLib files directory
   (default 1 GiB target, periodic `optimizeStorage`; see
   [STORAGE.md](STORAGE.md)).
2. PACK-1 — **done**: release packaging script (`tools/package-release.ps1`,
   exe + DLLs beside it, FIRST_RUN, SHA256SUMS, clean-dir smoke verified:
   extracted zip, PATH without `~/.cargo/bin`, `--mock --smoke` exit 0).
   Next open item is 3 (UI parity pass).
3. UI parity pass — **done** (exact folder badge counts, bottom Edit,
   Emoji/Stickers/GIFs tabs, main-menu drawer with working actions only;
   dialog-row detail remains conditional on the owner's screenshot check).
   Next open item is 4 (RX-4 reaction picker).
4. Reaction picker via `getMessageAvailableReactions` (RX-4) — **done**
   (picker precheck + optimistic toggle with RX-3 rollback; live error
   codes Manual-pending, owner may verify on the test DC). Next open
   item is 5 (read-only text selection).
5. Read-only text selection overlay (iced `text_editor`) — **done**
   (message menu → Select text; edit actions dropped, selection/copy
   pass through). Next open item is 6 (JumpTo anchoring).
6. JumpTo anchoring by measured row heights — **done** (height-estimated
   anchoring mirroring `build_rows`; replaces the row-index fraction).
   Next open item is 7 (About/diagnostics screen).
7. About/diagnostics screen (versions, renderer, proxy route, directory
   sizes only) — **done** (drawer → About; git hash injected by the
   packaging script, `unknown` for plain `cargo run`). Next open item is
   8 (notifications/tray ADR).
8. System notifications + tray + start minimized — ADR first if new
   dependencies/unsafe are needed; do not implement blindly.
   **Phase 1 done** (ADR 0012: `TG_RS_START_MINIMIZED=1` minimizes once
   after login); **phase 2 implemented 2026-12-13** (tray icon +
   balloons, `crates/tg-ui/src/tray.rs`) under the owner's "all tracks,
   review later" direction; live verification Manual-pending (T17).
   Next open item is 9 (keyboard navigation audit).
9. Keyboard navigation audit against docs; implement listed shortcuts only.
   — **done** (documented set verified in code; Esc now also closes
   drawer/about; Ctrl+F and ↑ scope to the logged-in main view).
   Next open item is 10 (audit hygiene).
10. Audit hygiene: remaining open findings (A10, A13–A17, A19–A22 in
    [STATUS.md](STATUS.md)) — **done** (A10/A17/A19/A20/A21/A22 fixed in
    code; A13/A14 verified by re-reading the frozen scopes; A15 exercised
    by a shutdown test; A16 verified with bounded live paths). FINISH-1
    list complete **in code including ADR 0012 phase 2** (2026-12-13);
    remaining is the owner live-smoke gate and live verification of items 8-10 (Manual-pending).

Live smoke (owner, mutating checks only in Saved Messages) gates the
ADR 0010 grammers retirement; it is tracked as debt in BACKLOG.md, not
as a slice.

## Design port track (owner-directed 2026-12-13)

Owner direction: port the original Telegram Desktop design
module-by-module under our Iced architecture (feasibility analysis
and full slice plan in [DESIGN.md](DESIGN.md) §«Corrected port
plan»; provenance rules in [PORTING.md](../PORTING.md)). This
supersedes the M1–M5 modal ordering sketched earlier the same day.
Order, top to bottom; each slice carries a PORTING.md row, value-
pinning tests and an owner screenshot diff against the 7.5.3
night captures in `reference/`:

0. **Foundation** — palette generator (0.1, `colors.palette` +
   night theme → `theme.rs` check), own-profile data via `getMe`
   (0.2), tinted-icon pipeline from `Resources/icons` (0.3), real
   `bubble_tail` asset (0.4).
1. **lib_ui widget ports** — buttons, checkbox/toggle, sliders,
   dropdown menu reimplemented as Iced widgets with ported
   metrics/states.
2. **Screens by tdesktop module** — `window_main_menu` drawer
   completion, `dialogs` completion, `history`/`chat_helpers`
   (pinned bar, menus, composer), `settings/sections` multi-page
   modal (incl. proxy box), `info/profile` right column, `boxes`
   surfaces (confirm, forward restyle, About card).
3. **Folders manager** — `settings_folders` + chat-filters tabs:
   create/edit/delete/reorder from a modal (account-mutating,
   owner-live on test DC first).
4. **Gated extras** — emoji sprite data, Phase B media surfaces,
   light theme via the palette generator, Phase C items; tray
   (ADR 0012 phase 2) implemented 2026-12-13, live check Manual-pending.
   Status 2026-12-13 (owner: all tracks, review later): Tracks 0–3
   implemented (palette generator, `getMe`, icon pipeline, bubble
   tail; lib_ui controls; screens 2.1–2.6; folders manager), plus
   Track 4 light theme and tray phase 2. Remaining gated: emoji
   sprite slicing, Phase B media playback surfaces + animated
   stickers (dep-policy decision needed), Phase C majors. Live
   checks T14–T19 in MANUAL_TESTS.md are Manual-pending.
   Status 2026-12-13: light theme (`ThemePref` + day tokens via
   the palette generator) and tray/balloons (ADR 0012 phase 2)
   implemented, both Manual-pending live. Still open by decision:
   emoji sprite slicing (system-font emoji renders today; sprite
   port is data work with low visual delta), animated stickers and
   in-app voice/video playback (Phase B — blocked on dep policy:
   no audio/Lottie crates are in the allowed stack, needs an owner
   dep decision like `qrcode` got), multi-account / secret chats /
   calls / i18n / plugins (Phase C majors; calls additionally need
   a VoIP native library tdjson does not ship).

## Desktop and message handling (2026-12-14)

- `70fe054` — outgoing rows wait for acknowledgement, late acknowledgements
  preserve server order, retries retain upload and sticker routes. Rail,
  sidebar, composer, bubbles and confirmation layout updated.
- TDLib message summaries — all 93 client constructors in the pinned build
  have explicit mappings for history, dialogs, search and reply excerpts.
  Captionless attachments retain a label. Manual-pending (T21).
- Structured message cards — link previews, polls, quizzes, checklists and
  service events now keep protocol detail in the app snapshot. Poll voting and
  checklist task updates use typed TDLib calls and the mock covers their
  server-confirmed refresh. Manual-pending (T22).

## Profile photo and proxy settings (2026-12-15)

Phase A follow-up to design slices 2.5 and 2.4. Auto coverage uses MockTg
and typed fixtures. [Manual-pending checks](history/MANUAL_TESTS.md) cover the
owner screenshots and test-DC behaviour (T18, T23, T24).

1. **Profile photo.** The dock now follows the selected chat's circular
   112 px avatar. Initials remain until its own image arrives.
2. **Proxy settings.** The dialog lists distinct registered servers with
   measured delays, per-row menus and a fixed footer. It supports direct,
   manual Windows and custom routes, IPv6 preference and auto-switch.
3. **Add and edit proxy.** A separate dialog validates MTProto, SOCKS5
   and HTTP CONNECT. Address-only edits can keep saved credentials.
   Cancel and Esc discard edits.
4. **Connection behaviour.** Startup restores the saved route per database.
   The [recovery policy](decisions/DECISIONS.md#proxy-recovery) separates
   TDLib readiness from probe results and limits automatic switching to
   registered proxies in custom mode.

TDLib 1.8.61 supports MTProto, SOCKS5 and HTTP. **WEB** in the reference
editor needs a separate transport assessment. The HTTP `http_only` flag
does not implement Telegram Desktop's WEB protocol. Enable each option only
when the client can apply it.

## Release startup experiment (2026-12-15)

Use `cargo build --release --config tools/release-fat.toml --target-dir target/fat-smoke`
and run the resulting binary with `--mock --smoke`. The [experimental
profile](../tools/release-fat.toml) uses fat LTO and aborts on panic.
See [PROGRESS.md](PROGRESS.md) for the run and [DECISIONS.md](decisions/DECISIONS.md#release-startup-experiment)
for the trade-off.

## Launch performance (2026-12-16)

Owner report: opening the client feels slower than the original Telegram
Desktop. Measured on the release build (process start → visible client
window, `--mock`): 986 ms on the first launch of a fresh copy, 416–431 ms
warm, so the window is not the slow part; the real-mode wait after it is
not instrumented yet. The owned sequence (order and status in
[BACKLOG.md](BACKLOG.md) §«Launch performance»): a repeatable launch
harness, opt-in phase marks through `tg_core::perf`, a shipped `strip` +
fat-LTO profile with unwinding kept, a bounded dialog cache for an instant
list, and a lazy `tdjson` start only if the marks show the DLL load
dominating.

## Phase B — broader media

- Animated sticker playback (.tgs decoder) and in-app playback surfaces
  remain Phase B. Already landed: voice/video/audio/document tiles with
  durations opening the system player via the extension allowlist, GIF
  first-frame inline, lightbox zoom, multi-forward, chat mute (2026-12-11).
  Partial text selection is v0.1 finish item 5 above, not Phase B.

## Phase C — platform and accounts

- Linux support requires the [graphics settings and recovery path](#graphics-api-selection).
- Multi-account, secret chats, calls, i18n, WASM plugins, expanded Vim mode
  and theme editor. (Light theme landed 2026-12-13 via the design port
  track — day-blue in Settings, dark default unchanged; it is no longer
  a Phase C item.)
- Owner direction recorded in [DECISIONS.md](decisions/DECISIONS.md):
  plugins are deferred; a TUI frontend comes only after the `tg-app` seam
  is proven by the GUI; customization comes after tdesktop parity.

## Beyond the horizon

- Porting `tg-ws-proxy` inside the client: a separate networking project with
  its own WebSocket/obfuscated2 tests; the bridge stays unchanged in phase A.
- Full Tantivy-style local indexing is intentionally not planned. Current
  search (TDLib default): `search_messages` (global) and
  `search_chat_messages` (in-chat) via the adapter, relevance-bound by
  query/selection epochs over the bounded loaded cache. The grammers-era
  `messages.search` wording is legacy (frozen path only).
