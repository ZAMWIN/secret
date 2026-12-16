# Manual smoke checklist — phase A

The owner runs the Iced client with a real test account and a second test
account, compares against Telegram Desktop (English UI, dark theme), and
records `PASS` / `FAIL` with the build hash. Nothing here is automated.
Record the build hash: `git rev-parse --short HEAD` → `______`.

| # | Steps | Expected result | Status | PASS/FAIL |
| --- | --- | --- | --- | --- |
| 1 | Start with an existing session through the proxy | Connects, dialog list loads, pts/qts/seq survive restart | Manual-pending | |
| 2 | Restart immediately after a live update | No duplicate messages, no gap warning | Manual-pending | |
| 3 | Send a message, then kill the app before ack | Message reappears as sending/failed, Retry succeeds | Manual-pending | |
| 4 | Send from a second device while the client is open | Live bubble appears in the correct chat, unread badge updates | Manual-pending | |
| 5 | Open a private chat | Header shows name and online/last seen, 56 px header | Manual-pending | |
| 6 | Open a group with a sender-prefixed preview | Sidebar shows coloured `Name: text` (D1) | Manual-pending | |
| 7 | Receive a photo/sticker preview | Sidebar shows media icon + coloured `Photo`/`Sticker` label (D2) | Manual-pending | |
| 8 | Pin a chat | Small pin glyph on the right of the row, not in the name (D3) | Manual-pending | |
| 9 | Mute a chat and compare badges | Muted badge is grey, normal badge is accent (D4) | Manual-pending | |
| 10 | Open the Archived folder | Special icon, bold title, `...and N more chats` preview, badge (D5) | Manual-pending | |
| 11 | Inspect the folder rail | 72 px rail (default), icon+caption, corner badge, active highlight, Edit at bottom (D6) | Manual-pending | |
| 12 | Have no chat selected | Centred pill `Select a chat to start messaging` (D7) | Manual-pending | |
| 13 | Compare sidebar row height and avatar | 62 px row, 46 px avatar fallback | Manual-pending | |
| 14 | Check timestamps across boundaries | Today `HH:MM`, <7d weekday, older `DD.MM.YY`, local time | Manual-pending | |
| 15 | Send a long message and a long URL | Words are not broken; a single long token wraps by characters | Manual-pending | |
| 16 | Inspect bubbles | Max width ≤430 px, 12 px radius, 8 px gaps, outgoing blue, incoming dark | Manual-pending | |
| 17 | Check consecutive messages from one sender | Grouped with avatar/name only on the last incoming bubble | Manual-pending | |
| 18 | Check message clock and ticks | Local `HH:MM`, ✓ then ✓✓ after read | Manual-pending | |
| 19 | Cross midnight in the feed | Centred Today / Yesterday / November 25 pill | Manual-pending | |
| 20 | Send a message with bold/italic/code/link | Entity styles render; spoiler/blockquote fall back to plain | Manual-pending | |
| 21 | Scroll a 10k-message chat | No freeze >50 ms; older pages prepend without jumping | Manual-pending | |
| 22 | Jump to bottom while unread | Jump button with new-message badge; scroll to end marks read | Manual-pending | |
| 23 | Press Enter / Shift+Enter | Enter sends, Shift+Enter inserts newline; composer grows to ~160 px | Manual-pending | |
| 24 | Press Up on an empty composer | Edits the last outgoing message; Esc cancels | Manual-pending | |
| 25 | Reply, forward, edit, delete, copy | Reply banner jumps to target; Forward turns the next chat click into a forward with a cancel banner (Esc cancels); confirm delete applies to that message; clipboard copy shows `Copied` | Manual-pending | |
| 26 | Click a photo preview, close with ✕ / outside click / Esc, then send a photo with caption while using another chat action | Full-screen viewer opens immediately on preview, upgrades to a bounded 1440 px image, preserves aspect ratio, closes by all three routes; upload shows a pending row without blocking other actions, then becomes sent or visibly failed | Manual-pending | |
| 27 | Receive and view a static sticker | WebP transparency preserved; animated sticker shows placeholder | Manual-pending | |
| 28 | Open the emoji picker | Categories insert glyphs; colour glyphs render via system font fallback | Manual-pending | |
| 29 | Search in chat and globally | 300 ms debounce, Chats/Messages sections, jump+highlight | Manual-pending | |
| 30 | Type a draft and restart | Draft survives restart and shows `Draft:` in red in preview | Manual-pending | |
| 31 | Watch unread indicators | Rail/list/header `(N)`, red taskbar circle capped at `9+` | Manual-pending | |
| 32 | Compare read state with the original client | Marking read here marks read there and vice versa | Manual-pending | |
| 33 | Observe typing and online | Throttled ~5 s sending, `typing...` in header, online/last seen match | Manual-pending | |
| 34 | Open a profile panel | Avatar, name, @username, phone if available, Copy ID | Manual-pending | |
| 35 | Change settings and scale | Header gear opens the local panel; font 80–150% applies live; Send with Enter and unread counters toggle and survive restart | Manual-pending | |
| 36 | Clear Cache + storage limit | Manual Clear Cache still clears to ~(almost) zero by design. Separately, with a `storage_limit` selected in Settings (default 1 GiB), after the periodic optimizer runs the TDLib `files/` directory trends toward the cap — **not** an absolute ≤cap at every instant: empty file-type filters spare thumbnails/profile photos/stickers/wallpapers and the 3600 s immunity window lets recent files survive. Messages/text/history intact either way. (The old “≤200 MiB” wording described only the frozen grammers cache.) | Manual-pending | |
| 37 | Resize/move window and restart | Geometry persists; minimum 940×600; never starts maximized | Manual-pending | |
| 38 | Edit `config.toml` rail side/widths/panel order | Panels follow `panel_order` and `rail_side`, `archive_in_rail` hides the archived folder, and `composer_min_height` sets the empty composer height without a rebuild | Manual-pending | |
| 39 | Log Out (last!) | Confirm → session cleared → login screens | Manual-pending | |
| 40 | Run `cargo run -- --mem-report` | Record RSS/startup/scroll numbers in the baseline columns below | Manual-pending | |

## Fix-pass additions (mutating steps are for the owner only)

| # | Steps | Expected result | Status | PASS/FAIL |
| --- | --- | --- | --- | --- |
| 41 | `cargo run` with the existing session | Banner shows version/mode/session path/proxy; window opens in ≤2 s; process stays alive | Manual-pending | |
| 42 | Start with no session file | GUI phone → code → 2FA screens; never a silent exit | Manual-pending | |
| 43 | Disconnect the proxy and start | Offline banner with Retry; UI remains usable; no crash | Manual-pending | |
| 44 | Compare sidebar dates with tdesktop | Today `HH:MM`, weekday, `DD.MM.YY` — no `01.01.70` anywhere | Manual-pending | |
| 45 | Compare feed date pills | Centred `Today` / `Yesterday` / `November 25` pill, not a partial strip | Manual-pending | |
| 46 | Send short and long messages | Bubble width shrinks to text, capped at 430 px | Manual-pending | |
| 47 | Send from self and receive from a peer | Outgoing right/blue with ✓✓, incoming left/dark | Manual-pending | |
| 48 | Three consecutive messages from one sender | Consistent 40 px left gutter; sender name on first incoming, round 34 px avatar beside last; 2 px gaps inside, 8 px between; 4 px tail | Manual-pending | |
| 49 | Inspect dialog rows | 62 px rows, round 46 px avatar, single-line ellipsised name/time/preview, coloured sender prefix, media icon+caption, compact centered unread badge, pin glyph | Manual-pending | |
| 50 | Open Archived | Same row component with avatar and left block; header icon + bold title + `...and N more chats` + badge | Manual-pending | |
| 51 | Inspect chat header | Full-width 56 px strip: name/status left, search/Latest/`⋮` right; status and notice rows also span the chat pane | Manual-pending | |
| 52 | Click the search icon | Search panel opens; Ctrl+F focuses it; Esc closes it | Manual-pending | |
| 53 | Inspect send/emoji controls | Send button is a paper-plane, emoji button visible; emoji panel anchored above composer | Manual-pending | |
| 54 | Toggle emoji twice / press Esc / click a chat | Panel closes on toggle, Esc and outside click | Manual-pending | |
| 55 | Inspect scrollbars in feed and sidebar | 8 px themed thumb `#2b3a4a`, accent on hover, transparent track | Manual-pending | |
| 56 | Receive messages from a second account | Window title `(N) tg-rs` and red taskbar circle capped at `9+` match real unread | Manual-pending | |
| 57 | **Owner only:** send / edit / delete / reply / forward | All mutations work against the live account and match tdesktop | Manual-pending | |
| 58 | Verify FP3-1 in a private chat, group and channel | Self-authored bubbles are right/blue; incoming bubbles are left; group authors show full name or `@username`; channel posts identify the channel | Manual-pending | |
| 59 | Compare custom folders with Telegram Desktop | Include/exclude peers, contact/bot/group/broadcast categories, unread, muted and archived filters match; folder unread counts stay current | Manual-pending | |
| 60 | Load a large dialog list and switch chats | Dialog count is not shown as presence; short informational notices appear separately and clear after five seconds or an action | Manual-pending | |
| 61 | Inspect long sidebar labels in Latin, CJK, RTL and emoji-ZWJ | Names and previews remain one line with an ellipsis; every row stays 62 px | Manual-pending | |
| 62 | Open a message action menu | Compact actions stay attached below the selected bubble, aligned to its side; confirmation applies only to that message | Manual-pending | |
| 63 | Open chats with cached photos and new photos; scroll the sidebar and group history; revisit a message whose media preview previously failed | Only visible sidebar rows and visible group-message authors trigger avatar loads; avatars appear without restarting, no more than three avatar downloads run concurrently, and failed preview retries are throttled; photo/sticker previews retain aspect ratio and initials remain as fallback | Manual-pending | |
| 64 | Open replies to recent and older messages in private chats and groups | Each reply bubble shows the original sender and a compact, one-line excerpt; sender labels stop at 16 characters, and missing older targets show an explicit placeholder instead of a blank quote | Manual-pending | |
| 65 | Edit a message from another client and receive it here | The bubble text updates and the footer shows an `edited` marker; unedited messages keep the plain clock | Manual-pending | |
| 66 | Open a group and compare senders | Every author keeps one stable palette colour across chats instead of a shared blue | Manual-pending | |
| 67 | Turn unread counters off in the settings panel | Sidebar badges and the title `(N)` disappear while chats stay reachable; turning them back on restores the counts | Manual-pending | |
| 68 | With `TG_RS_PERF=1`, compare release startup with `TG_BRIDGE_NODELAY` unset and set to `1`; keep account, proxy and time window constant, run each 7–10 times, discard the first run | Record min/median/max for startup milestones and each dialog/history network-call duration; timing lines contain only static event labels and elapsed time | Manual-pending | |

## TDLib live checklist (ADR 0010 gate — owner only, mutating checks in Saved Messages only)

All Manual-pending. Mutating steps (send/edit/delete/react/forward/mute/
logout) run **only** in «Избранное» (Saved Messages) unless the owner
directs otherwise for a specific check.

| ID | Check | Expected |
| --- | --- | --- |
| T1 | Login on all three routes (Direct/VPN, Native MTProto to tg-ws-proxy, SOCKS bridge) | Each route connects; switching via the login toggle reconnects in place |
| T2 | Folders / order / pins | Server folder order and pinned chats match Telegram Desktop |
| T3 | History both directions without reopening | Page up to older and back down to the true tail; Latest works |
| T4 | Send / receive / reactions / reply quotes | Send acks resolve (no stuck “Sending”); reactions toggle; reply quotes show real sender+text |
| T5 | Logout → relogin | Sign out returns to login; relogin restores dialogs |
| T6 | Launch → dialogs ≤30 s | Wall-clock on the owner's machine, cold start |
| T7 | GUI memory after scrolling | Private Working Set (WMI `WorkingSetPrivate`) sampled after scrolling per MEMORY.md protocol; budget ≤200 MB Private Working Set — record the figure with binary/renderer/backend/scenario/time |
| T8 | tiny-skia scroll/zoom smoothness at owner scale | Feed scroll with images and lightbox zoom to 400% feel acceptable on the default renderer |
| T9 | `files/` actually shrinks toward the selected cap | Size (only) before/after optimizer runs; spared types + immunity window may keep it above cap transiently (see #36) |
| T10 | System player / GIF | Voice/video/audio tiles open in the system player; GIF animates externally, first frame inline |
| T11 | Sticker round-trip | Picker shows catalogue; sent sticker appears for the peer |
| T12 | Settings toggles live | Auto-download pause, hidden view counters, sender-avatar toggle take effect without restart where designed |
| T13 | Network drop 30 s → reconnect | Visible offline state, then reconnect and live updates resume without reopening the chat |
| T14 | Custom folders CRUD (port Track 3) | Create a folder in Settings → Chat Folders (title/icon/flags/pin a chat), see it in the rail with its chats; reorder ↑/↓ (rail order follows); edit title; delete via confirm (chats stay in All). Test DC first |
| T15 | Pinned message bar (port 2.3a) | Pin a message from its menu → bar appears under the header; click jumps to it; × hides it; Unpin from the message menu removes it |
| T16 | Light theme (port 4a) | Settings → Theme toggles Dark/Light live (bubbles included); persists across restart; screenshots at owner DPI for both |
| T17 | Tray icon + balloons (ADR 0012 phase 2) | Tray icon appears after login (real mode); incoming message in another chat while unfocused/minimized shows a balloon with that chat's name (muted chats silent); clicking the icon restores the window; Advanced → Show tray icon off removes it, on brings it back |
| T18 | Proxy dialogs on the test DC | Compare the list and editor with the screenshots. Add MTProto, SOCKS5 and HTTP entries. Verify validation, masking, Cancel and Esc. Edit the port while retaining credentials. Check same-address entries remain distinct. Select another route before removing the previous server. |
| T19 | Block + destructive confirms (ports 2.5/2.6, test DC only) | Profile Block → peer blocked (send fails server-side), Unblock reverses; header ⋮ Clear history and Delete chat ask via confirm modal (Cancel changes nothing, Esc cancels); confirm card shows the chat avatar |
| T20 | Production dialogs frozen at last sync (owner report 2026-12-13) | Launch on the production account after days offline: dialog order/previews must catch up to the true latest messages without restart; a new message sent from the phone while the client is open must arrive live. If still frozen: note whether the open chat updates live but rows stay stale, and check the log for `live stream lagged` / `TDLib update stream lagged` warnings (counts only, no ids). Agent hypothesis (unconfirmed): startup sync burst overflows the 256-entry broadcast buffers; lag recovery refetches only the open chat, so dropped position/last-message updates leave previews at bootstrap values (see PROGRESS docs-polish-3 entry) |
| T21 | Message summaries | Compare a contact, call, expired attachment, poll and service event in history, the dialog list, a reply and matching search results. Check a link without preview still shows its text. |
| T22 | Structured message cards | In a group containing a link, poll, quiz and checklist, open the cards. Open the link, vote once and confirm results update, select multiple answers and submit, then complete/reopen a checklist task. Confirm service events are centered and do not merge into adjacent bubbles. |
| T23 | Profile photo | Open the dock before the avatar loads. Compare the circular image with the header. Switch chats during loading and verify the old image never appears in the new profile. |
| T24 | Proxy recovery on the test DC | Check IPv6, Windows manual settings and a restart in each mode. Drop the active custom proxy with auto-switch off, then on. Verify measured delays, connection status and recovery. With every server unavailable, verify the client stays proxied. Restore one server and check reconnection. |

## Test-DC smoke (TDLib test servers — owner-run, isolated environment)

TDLib's test data centers are a completely separate environment: test
accounts cannot see production chats and production cannot see them. This
is the safest way to exercise login/flows live without touching the real
account. Automated agent checks remain mock-only; this section is for the
owner's interactive run (a login code still has to be entered by a human).

1. Set `$env:TG_TD_USE_TEST_DC = "1"` (exact value `1`). Your own
   `TG_API_ID`/`TG_API_HASH` are still required.
2. The database/files live under `%APPDATA%\tg-rs\tdlib-test` (never the
   production `tdlib` tree); the startup banner must show `dc=test`.
3. Sign in with a **test account** (phone/code/2FA as prompted). Code
   length is server-driven (`authenticationCodeTypeSms.length`); test
   accounts historically used a 5-digit code — if you get
   `PHONE_CODE_INVALID`, re-check the code from the account's other
   logged-in session/app instead of retrying blindly.
4. Note: registering a *brand-new* test account from third-party apps may
   be disabled by Telegram (register once via the official client's test
   login: iOS Settings ×10 → Login to another account → Test), then sign
   in here with that account.
   Concrete run (PowerShell, from the repo root or the unpacked zip folder):
   `$env:TG_API_ID = "<yours>"; $env:TG_API_HASH = "<yours>"; $env:TG_TD_USE_TEST_DC = "1"; cargo run` (or `.\tg-rs.exe`).
   Check the banner line reads `dc=test` before entering any phone/code.
   Enter the test account's phone number (with country code), submit, then
   enter the code that arrives for that test account (length is
   server-driven — read it from the code message/type shown by the login
   flow steps in the GUI; do not guess a fixed length). If the GUI asks
   for a name (WaitRegistration), the account is not registered yet —
   register it via the official client route above first, then retry.
   Remove-Item Env:TG_TD_USE_TEST_DC to return to production.
5. Exercise send/edit/delete/react/forward/logout freely here — nothing
   touches the production account. Delete `tdlib-test` to reset.
   RX-4: open a message menu → React → the picker must list the server's
   available reactions for that message; picking one toggles it, and a
   rejected pick rolls back with a toast (live error codes Manual-pending).
6. Unset the env var to return to production (`dc=prod`, `tdlib` tree).

Status: Manual-pending (switch implemented; owner to run the flow).

### QR sign-in (owner-run)

1. On the login screen choose QR authentication; a QR image appears
   (the underlying link is never displayed as text and never logged).
2. Scan it with the phone app (Settings → Devices → Link device) and
   confirm; the client signs in without phone/code.
3. Back path: from the QR waiting state, Back returns via Logout to the
   login choice — no half-authorized session is left behind.

Status: Manual-pending (flow implemented; owner live scan outstanding).

## Device matrix (sample at least the shaded rows for v0.1)

| Dimension | Values to sample | Status |
| --- | --- | --- |
| OS | Windows 10, Windows 11 | Manual-pending |
| DPI scale | 100%, 125%, 150% | Manual-pending |
| Renderer | tiny-skia (default) vs wgpu DX12 / Vulkan | Manual-pending |
| GPU/driver | Old Intel driver (owner machine) vs a second machine if available | Manual-pending |
| RAM | Owner machine; one low-RAM sample if available | Manual-pending |
| Linux / macOS | Phase C — **not promised for v0.1** | — |

## Baseline supplied by the owner (fill in the morning)

| Metric | Our client | Telegram Desktop |
| --- | ---: | ---: |
| Idle RSS (MiB) | | |
| RSS after 10k messages (MiB) | | |
| Warm start to dialogs (ms) | | |
| Worst scroll frame (ms) | | |
| Visual fidelity score (/100) | | |

Startup dialog counts are not shown as notifications. Short informational
notices stay separate from chat presence and clear after five seconds or an
action. Live verification of folders, assets, menus and timing is the purpose
of this checklist.
