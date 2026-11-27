# Decisions

| Stage | Context | Alternatives | Decision and trade-off |
| --- | --- | --- | --- |
| S0 | Slint 1.19.1 sets the build floor | Retain the inaccurate declaration; downgrade Slint | Declare Rust 1.95 and keep Slint. Rust 1.99.1 is the verified toolchain; no build was run on exactly 1.95. |
| S0 | GPL-derived ports | Replace the ports; adopt GPL | Adopt GPLv3 or later; see [ADR 0001](../adr/0001-relicense-gplv3.md). |
| S0 | Preserve working sign-in during the rewrite | Big-bang replacement; incremental migration | Migrate through a feature-gated path; see [ADR 0002](../adr/0002-ui-app-rewrite.md). |
| S0 | Local search backend | Replace with a cache scan; retain; expand | Retain Tantivy's existing scope; see [ADR 0003](../adr/0003-local-search.md). |
| S0 | Feature and roadmap documents already exist under `docs/` | Move them to root; duplicate them; update in place | Update in place to preserve inbound links from research and verification notes. |
| S0 | Automated tests must not contact Telegram | Read application data; run local fixtures | Run with Cargo offline. Baseline includes an existing loopback test with a fake MTProto endpoint; the proxy contract should also be testable with in-process byte streams. |
| S0 | Existing bridge integration opened loopback sockets | Keep socket-level test; exercise shared relay with `tokio::io::duplex` | Exercise the same SOCKS5 exchange, DC mapping, upstream handshake and encrypted relay with in-process streams. TCP listener setup is no longer exercised by this test. |
| S1 | Nonce ownership | Match text/time; rely on grammers' generated nonce; supply a nonce in TL | Use `messages.sendMessage` and reconcile on `UpdateMessageID`; retry the same nonce. The prototype holds pending sends in memory only. |
| S1 | Scope of the parallel app core | Change the default executable first; introduce a library boundary | Compile `v2` separately and test it against a channel-based fixture. It starts with text sends and live message acknowledgements; legacy remains the default entry point. |
| S2 | Dialog navigation and timestamp presentation | Emoji icons and shared relative timestamp; monochrome icons and local clocks | Use original theme-tinted SVGs in a separate rail, move Archive into the rail, and format bubble clocks independently of dialog previews. |
| S3 | History layout and grouping | Count rows or estimate height; use measured row positions | Keep the existing pixel anchor for prepends. Group known consecutive senders within five minutes and break groups at day and unread boundaries. Let the reader jump to the latest message without a history refetch. |
| S4 | Text sends and drafts | Let grammers choose a new nonce; share an explicit MTProto send with the desktop and v2 core | Reconcile by Telegram `random_id`, keep failed sends in memory, and run send jobs off the worker. Local drafts are keyed by chat and saved separately from the session. Reply jumps currently target loaded rows; quick emoji append to the draft. |
| S5 | Menu targets | Use the selected row; capture stable peer and message IDs | A menu can outlive a sidebar reorder. Destructive confirmation carries the original target and the worker verifies outgoing ownership. The forwarding picker lists conversations already loaded by the client. |
