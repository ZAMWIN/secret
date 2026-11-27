# Feature matrix

Baseline implementation audited against `1e25c93` on 2026-11-28. **Auto** means
the behavior named in the verification column has offline coverage.
**Manual-pending** means the account owner has yet to verify it against Telegram.

| Feature | Current behavior | Verification |
| --- | --- | --- |
| Sign-in, 2FA, proxy and updates | grammers SRP, SQLite session, SOCKS5→MTProto bridge, gap-aware updates. Live edits and deletions update loaded history and the index. Live read receipts are pending. | Auto: auth transitions, bridge byte flow, scoped index deletion; Manual-pending |
| F1 Optimistic send | The desktop worker keeps pending or failed messages across chat switches. RPC and stream acknowledgements reconcile by nonce; Retry reuses the nonce. | Auto: nonce mapping, identical-text isolation, outbox retry; Manual-pending |
| F2 Edit | Edit an outgoing message through its menu or press Up in an empty composer. Cancel restores the previous draft. | Auto: cache replacement; Manual-pending |
| F3 Delete | Confirm before deleting a server-accepted outgoing message. Worker rejects stale chat targets and incoming messages. | Auto: target validation and cache removal; Manual-pending |
| F4 Reply | Reply banner and reply RPC. A reply bubble can jump to its target in loaded history. | Auto: loaded-target jump; Manual-pending |
| F5 Forward | Choose a destination from loaded conversations; Telegram preserves original attribution and media. | Manual-pending |
| F6 Copy | Message text via arboard on blocking pool. | Manual-pending |
| F7 Context menus | Message actions and dialog Mark as read, Pin/Unpin, Archive/Unarchive. | Manual-pending |
| F8 Dialog organization | Paged dialog cursor, archive, server filter categories and exclusions, ordered custom-folder pins and folder-specific pin actions. | Auto: paging, stable selection, filter priorities and pin order; Manual-pending |
| F9 Search | Debounced global peer/message results and merged Tantivy/Telegram chat results. Both page through Telegram results up to 250 displayed rows; message hits open the surrounding earlier history. | Auto: index round-trip, scoped deletion, merge; Manual-pending |
| F10 Photos | Thumbnail, on-demand full-size lightbox, deduplicated disk cache, optional captions, upload progress and cancellation before sending. Completed attachment files use a 200 MiB LRU cap. | Auto: cache races and eviction, image mapping, progress; Manual-pending |
| F11 Static stickers | Still WebP retains its original pixels; unsupported animation and broken files show placeholders. | Auto: exact-pixel WebP fixture and undecodable fallback; Manual-pending |
| F12 Emoji picker | Five quick choices append to the composer. Windows prefers FemtoVG for color glyphs via system font fallback. | Auto: Unicode through styled-text conversion; Windows color rendering Manual-pending |
| F13 Drafts | Per-chat text in atomically replaced JSON; normal drafts are kept while editing. | Auto: round-trip, edit preservation; Manual-pending |
| F14 Typing | Throttled outgoing activity and a chat-level indicator that expires or clears on message/cancel. | Auto: throttle and expiry; Manual-pending |
| F15 Presence | An open peer profile displays Telegram-provided availability, updates live, and expires online status locally. Hidden presence stays blank. | Auto: hidden/expired status fixtures; Manual-pending |
| F16 Peer profile | Open Profile from the chat header for avatar, name, public username and copyable ID. | Manual-pending |
| F17 Settings | My Account, Chat Settings, Advanced, Help; theme/font/Vim preferences use atomically replaced JSON with legacy read compatibility. Advanced reports and clears media cache. | Auto: JSON replacement and legacy migration; Manual-pending |
| F18 Unread | Chat-list badges and feed marker, per-folder totals, and inbox totals in the title and Windows taskbar overlay. Totals cover loaded conversations. | Auto: totals, feed marker, overlay bitmap; Manual-pending |
| F19 Keyboard | Enter/Shift+Enter, Esc, j/k navigation, Up to edit, Ctrl+F to focus search in the open chat. | Manual-pending |
| F20 Log out | Confirmation in settings, bounded remote invalidation attempt, local session removal and return to login. | Auto: MockTg invalidation and fixture session removal; Manual-pending |
| History and layout | Bubbles size to content within the pane, show a local clock, and group consecutive messages from the same sender. Older pages stay anchored, and the reader can jump to the latest message. | Auto: headless width/height, prepend, conditional follow and jump; sender/day/unread grouping; Manual-pending |
| Performance | Bounded update queue, 1,000 dialogs, 500 rows in the open chat and media decoding on a blocking worker. `--mem-report` measures a socket-free Windows or Linux fixture. | Auto: 10k-message/1k-dialog workload and bounded image fixtures; live-client profiling Manual-pending |
