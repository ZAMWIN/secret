# Feature matrix — phase A (Iced)

**Auto** means the named behavior has offline coverage (`cargo test --all`).
**Manual-pending** means the account owner must verify it against Telegram and
the original client in the morning. Visual beauty is never auto-graded.

| Feature | Phase A behavior | Verification |
| --- | --- | --- |
| Layout core | Word wrap with cached measurement, long-word flow, bubble bounds, UTC/local dialog dates. | Auto: hidden harness; Manual-pending: rendered wrapping |
| S0 foundation | GPLv3, MSRV 1.88, Iced 0.14 pin, `slint-version` archive branch, vendored skill/icons. | Auto: gates + inventory |
| App core | One worker owns state; UI actions beat live events; incremental deltas; optimistic nonce send. | Auto: priority/ack/fixture tests; Manual-pending: real ack |
| Shell | Dark tdesktop tokens, 60 px rail, 320 px sidebar, 56 px header, auto-grow composer, layout TOML. | Auto: config/geometry tests; Manual-pending: visual |
| Sidebar deltas D1–D7 | Coloured group sender, media labels, pin icon, muted badges, archived aggregate row, rail badges, empty-state pill. | Manual-pending: visual diff with tdesktop |
| Feed | Virtualised rows with height cache, bubbles, entities, grouping, local clock, ✓/✓✓, date pills, reply headers. | Auto: state/delta/text/date tests; Manual-pending: visual + 10k scroll |
| Composer | Enter send, Shift+Enter newline, auto-grow, drafts, edit/reply, emoji, typing, FLOOD_WAIT retry. | Auto: worker/draft tests; Manual-pending: real sends |
| Menus | Reply/edit/copy/forward/delete with confirmation; dialog pin/archive/read actions. | Auto: action routing; Manual-pending: menus in live app |
| Folders | Server filters, archive, per-folder pins, unread aggregation, `(N)` title, Windows taskbar 9+ overlay. | Auto: folder/unread rules; Manual-pending: shell overlay |
| Search | Debounced local scan + server search, merged results, jump and highlight. | Auto: merge/rank tests; Manual-pending: live queries |
| Media | Photo pipeline, disk LRU, lightbox, captioned upload, static stickers, colour emoji fallback. | Auto: cache/decoder fixtures; Manual-pending: live transfers |
| Profiles/settings | Profile panel, JSON preferences, live font scale 80–150%, Clear Cache, mocked Log Out. | Auto: JSON round-trip; Manual-pending: account state |
| Login | Phone → code → 2FA (grammers SRP) GUI screens. | Auto: MockTg step tests; Manual-pending: real login |
| Performance | RSS budgets, 10k/1k stress, bounded caches, `--mem-report`. | Auto: offline workload; Manual-pending: native renderer |

Everything marked Manual-pending is recorded in `MANUAL_TESTS.md`; the user
marks it Done after the morning smoke.
