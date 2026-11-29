# Feature matrix — phase A + fix-pass (Iced)

**Auto** means the named behavior has offline coverage (`cargo test --all`).
**Manual-pending** means the account owner verifies it against Telegram and
the original client. Visual beauty is never auto-graded; the fix-pass closed
the concrete defects V1–V12 reported from screenshots.

| Feature | Current behavior | Verification |
| --- | --- | --- |
| Startup (W1) | Every launch prints a banner with version, mode, session path and proxy address. Real mode loads the SQLite session and grammers; `--mock` uses fixtures. Missing session/credentials show GUI login or an offline banner, never a silent exit. | Auto: mode/banner/path tests; Manual-pending: real launch |
| RealTg adapter | Full app `TgClient` over tg-core: GUI login (phone/code/2FA via grammers SRP), proxy autostart, 100-per-page dialog cursor, history by `offset_id`, nonce sends with `UpdateMessageID`, edit/delete/read/pin/archive/typing/search/profile/logout, live TL→app event bridge, biased UI-action priority. | Auto: mapping tests + gates; Manual-pending: read-only live verify |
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
