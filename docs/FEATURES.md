# Feature matrix

Baseline implementation audited against `1e25c93` on 2026-11-28. **Auto** means
the behavior named in the verification column has offline coverage.
**Manual-pending** means the account owner has yet to verify it against Telegram.

| Feature | Baseline behavior | Verification |
| --- | --- | --- |
| Sign-in, 2FA, proxy and updates | grammers SRP, SQLite session, SOCKS5→MTProto bridge, gap-aware updates. Live edits/deletions, typing and read updates are not applied. | Auto: auth transitions, bridge byte flow; Manual-pending |
| F1 Optimistic send | Negative local ID; accepted RPC replaces it. Failure removes bubble; text/time echo heuristic can misidentify a send. | Auto: local reconciliation; Manual-pending |
| F2 Edit | Own message edits via context menu; no Up shortcut. | Auto: cache replacement; Manual-pending |
| F3 Delete | RPC and local removal; no confirmation, UI allows foreign messages. | Auto: cache removal; Manual-pending |
| F4 Reply | Reply banner and reply RPC; no reply header or jump in history. | Manual-pending |
| F5 Forward | No forwarding UI. | Pending |
| F6 Copy | Message text via arboard on blocking pool. | Manual-pending |
| F7 Context menus | Message Copy/Reply/Edit/Delete; no dialog menu. | Manual-pending |
| F8 Dialog organization | 100-dialog cursor, server filters, archive row and global pins; filter semantics and per-folder pin order incomplete. | Auto: merge, archive, simple inclusion; Manual-pending |
| F9 Search | Global messages and in-chat search; local Tantivy first, server fallback. No peer discovery, debounce window, pagination or result jump. | Auto: index round-trip; Manual-pending |
| F10 Photos | Thumbnail and full download, lightbox, file picker; cache dedup and publication. No byte limit, upload progress or caption workflow. | Auto: cache race, image mapping; Manual-pending |
| F11 Static stickers | WebP path and Slint decoder; failures show placeholders. | Auto: undecodable fallback; Manual-pending |
| F12 Emoji picker | No picker. | Pending |
| F13 Drafts | One transient draft. | Pending |
| F14 Typing | No action or status. | Pending |
| F15 Presence | No online/last-seen information. | Pending |
| F16 Peer profile | Only current account details via settings. | Pending |
| F17 Settings | My Account, Chat Settings, Advanced, Help; theme/font/Vim preferences use key/value storage; cache size and clear actions. | Auto: preferences round-trip; Manual-pending |
| F18 Unread | Chat-list badges and feed marker; no rail/title/taskbar aggregation. | Auto: cache unread and feed marker; Manual-pending |
| F19 Keyboard | Enter/Shift+Enter, Esc, j/k navigation; no Ctrl+F or Up shortcut. | Manual-pending |
| F20 Log out | Confirmation in settings, invalidation attempt, session removal, return to login; no mock end-to-end path. | Manual-pending |
| History and layout | Bubbles size to content within the pane, show a local clock, and group consecutive messages from the same sender. Older pages stay anchored, and the reader can jump to the latest message. | Auto: headless width/height, prepend, conditional follow and jump; sender/day/unread grouping; Manual-pending |
| Performance | Bounded update queue and blocking-pool Tantivy. No RSS reporting, full cache budgets or stress workload. | Pending |
