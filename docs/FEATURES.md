# Feature matrix — phase A + fix-pass (Iced)

**Auto** means the named behavior has offline coverage (`cargo test --all`).
**Manual-pending** means the account owner verifies it against Telegram and
the original client. Visual beauty is never auto-graded; the fix-pass closed
the concrete defects V1–V12 reported from screenshots.

| Feature | Current behavior | Verification |
| --- | --- | --- |
| Startup (W1) | Every launch prints a banner with version, mode, session path and proxy address. **Default real mode is TDLib** (tdlib db/files under `%APPDATA%\tg-rs\tdlib`); the grammers SQLite session loads only under `TG_BACKEND=grammers` (frozen escape hatch); `--mock` uses fixtures. Missing session/credentials show GUI login or an offline banner, never a silent exit. `--mock --smoke` self-exits for automated smoke. | Auto: mode/banner/path tests; Manual-pending: real launch |
| TdTg adapter (default) | Full app `TgClient` over TDLib via typed `tdlib_rs` calls: GUI login (phone/code/2FA), three proxy routes behind the login toggle, server-ordered dialogs/folders, history paging both directions, ack-registry sends, edit/delete/read/pin/archive/mute/typing/search/profile/forward/reactions, live update bridge. | Auto: mapping/route tests + gates; Manual-pending: live smoke per ADR 0010 |
| RealTg adapter (frozen) | Full app `TgClient` over tg-core (grammers SRP login, proxy bridge, `offset_id` history, nonce sends). **Frozen escape hatch (ADR 0010): fixes only, no new features.** | Auto: mapping tests + gates; Manual-pending: read-only live verify |
| Dates (V1) | Raw TL seconds flow to Store and UI; local `chrono` offset applied to sidebar, feed clocks and date pills; fixtures are now-relative. `01.01.70` cannot be produced by a recent timestamp. | Auto: sidebar/feed regression tests |
| Bubbles (V2,V3) | `layout-core::bubble_width` shrink-to-fit with `min(480, chat-96)` cap, 120 floor; outgoing right, incoming left; 2/8 px gaps, 4 px tail, group avatar 34 with coloured name. | Auto: width/grouping tests; Manual-pending: visual diff |
| Sidebar/rail/archived (V4,V5,D1–D7) | 68 px rows, 48 px avatar, one-line ellipsis, coloured sender prefix, media icon+caption, unread badge by mute, pin glyph, archived row with special icon and aggregate preview. | Auto: ellipsis/time tests; Manual-pending: visual diff |
| Header/search (V6) | One 56 px strip: name+status left, search icon and more right; search opens a panel; Ctrl+F focuses, Esc closes. | Auto: keyboard handling tests; Manual-pending: visual diff |
| Icons/scrollbar/emoji (V8–V10,V12) | Semantic icons (send paper-plane, attach paperclip, search magnifier, pin/archive/edit/close), pale strokes on dark theme; 8 px themed scrollbars; emoji panel anchored above composer with toggle/Esc/outside close; auto-grow 52→160, Enter/Shift+Enter, per-chat persisted drafts with `Draft:` preview. | Auto: icon/height tests; Manual-pending: glyph visuals |
| Unread (V11) | Window title `(N) tg-rs` and Windows taskbar red circle capped at `9+` derive from real dialog unread totals; mock mode suffix `(Mock)`. | Auto: badge pixel/title tests; Manual-pending: live taskbar |
| Feed/live | Virtualised rows with height cache, entities, grouping, reply headers, anchored prepend, jump-to-bottom, mark-as-read. 10k MockTg stress without >50 ms freezes. | Auto: stress + delta tests; Manual-pending: live scroll |
| Profiles/settings/media | Profile panel, JSON preferences, live font scale, cache, logout, photo/sticker pipeline. | Auto: fixtures; Manual-pending: live transfers |
| Performance | RSS budgets, `--mem-report`, bounded caches, proxy bridge and session format unchanged. | Auto: offline workload; Manual-pending: native renderer |

Everything Manual-pending is in `MANUAL_TESTS.md` with the new fix-pass cases
41–57; the owner marks them Done after the daytime mutational smoke.

## Landed since the table above (2026-12-10/11) — nothing live is verified

| Feature | Current behavior | Verification |
| --- | --- | --- |
| Send ack + early-ack buffer | `local→random` ack registry; succeeded-before-response buffered (cap 64, TTL 10 s) | Auto: bridge/worker tests; Manual-pending: live send |
| Deleted tombstones | Per-chat bounded (512); stale pages/refetches cannot resurrect rows | Auto: state tests; Manual-pending: live delete |
| Server order/pins | Dialog order = `ChatPosition.order` desc (chat-id tiebreak); archive separate list | Auto: mapping tests; Manual-pending: live folders/pins |
| LoadNewer / MessagesAppend + latch reset | Symmetric paging (newest kept on append), page-failure latch reset, bottom-triggered newer requests | Auto: paging tests; Manual-pending: live scroll both directions |
| Scroll-origin fix | Bottom-anchored Iced offset read correctly; stale `FeedScrolled` ignored per chat | Auto: feed tests; Manual-pending: live scroll feel |
| Reply quote→content→getMessage | Quote first, then content, bounded cached fallback fetch | Auto: mapping tests; Manual-pending: live threads |
| Photo variant ≥720px + 480 inline slot | Smallest variant covering 720px; inline slot widened 360→480 | Auto: variant tests; Manual-pending: live sharpness |
| Footer-inline (bubble_geometry) | Footer on last text line when it fits (`layout-core::bubble_geometry`), own line otherwise | Auto: geometry tests; Manual-pending: live look |
| Big lone emoji 36px | Single emoji (ZWJ/skin-tone/flag aware) renders at 36px | Auto: glyph tests; Manual-pending: live font stack |
| Channel views + author signatures | Views from `updateMessageInteractionInfo.view_count` (no `updateMessageViews` in tdjson 1.8.61 schema); signature under bubble | Auto: wire-mapping tests; Manual-pending: live ticking counter |
| Mute / multi-forward / lightbox zoom | Chat mute via notification-settings read-modify-write; multi-target forward; zoom steps to 400% in scrollable | Auto: adapter/UI tests; Manual-pending: live round-trips |
| Media tiles + allowlisted opener | Voice/video-note/audio/document labeled tiles with durations; system player via extension allowlist; GIF first frame inline | Auto: allowlist hostile-extension tests; Manual-pending: system-player opening |
| Sticker catalogue/send | `get_stickers` catalogue, composer picker, send by remote id, optimistic rows | Auto: catalogue/send tests; Manual-pending: live round-trip |
| Settings toggles | Auto-download media gate, view counters, group sender avatars — persisted, default-on | Auto: persist/worker tests; Manual-pending: live effect |
| Storage limit + files size | `storage_limit` preference (500 MiB/1 GiB default/2/5 GiB), periodic `optimizeStorage`, Settings shows measured `files/` size | Auto: plan/timer tests; Manual-pending: directory actually shrinks to cap |
| ProxyRoute toggle | Login-screen Direct/Native/SOCKS toggle over env resolution; forced route without env = named error; Direct calls `disableProxy` | Auto: route-matrix tests; Manual-pending: live run per route |
| Search epochs | Query + selection epochs; stale results/errors dropped incl. A→B→A | Auto: epoch tests; Manual-pending: live search switching |
| Keyboard shortcuts (audited, FINISH-1 item 9) | Implemented documented set only: Enter sends (preference) / Shift+Enter newline (composer), ↑ on empty composer edits last own message (logged-in main view only), Ctrl+F opens+focuses search (logged-in only), Esc closes photo viewer/menus/emoji/search/settings/about/drawer/forwarding and cancels edit/reply, Esc/outside closes emoji panel. No other shortcuts are claimed; Vim mode remains post-MVP. | Auto: key-event tests (Esc coverage, ArrowUp scoping); Manual-pending: live key feel |
| Design port — shell (2026-12-13) | 72px folder rail with original glyphs, inset search pill, selected-row highlight, verified badge + preview ticks, tinted bubble tails, flat composer bar with ghost icons and round send, peer header block and right-docked profile panel, pinned-message bar with Pin/Unpin, drawer with own-profile cover. Tinted icons generated from tdesktop masks (`tools/generate-td-icons.ps1`). | Auto: token/mapping/builder tests; Manual-pending: T14–T19 in MANUAL_TESTS.md |
| Design port — settings/folders (2026-12-13) | Multi-page Settings modal (Chat Settings, Notifications, Advanced→Proxy, Chat Folders) with ported toggle/checkbox/slider controls; functional proxy management (list/enable/disable/remove/add MTProto+SOCKS5); custom-folder CRUD (create/edit/delete/reorder, pins picker); per-chat block/unblock and notification toggle in the profile dock; destructive confirm modal for clear-history/delete-chat/delete-folder. | Auto: spec/validation/navigation tests; Manual-pending: T14/T18/T19 |
| Light theme (2026-12-13) | Day-blue palette as an alternative to the dark default (Settings → Theme, persisted; dark remains default). Values generated/checked against `day-blue.tdesktop-theme` by `tools/generate-theme-tokens.ps1 -Day`. | Auto: day token tests + palette checker; Manual-pending: T16 |
| Tray + balloons (2026-12-13, ADR 0012 phase 2) | Windows tray icon (real mode) with tooltip, balloon on incoming messages outside the focused selected chat (muted chats skipped), click restores the window; Advanced → Show tray icon toggles it live. | Auto: icon pixel/mask tests; Manual-pending: T17 (icon look, click, balloon rendering) |
