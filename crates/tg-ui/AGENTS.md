# tg-ui

## Responsibility
Iced shell and rendering of app snapshots; converts UI input into `UserAction`.

## Real modules
- `src/lib.rs`
- `src/avatar.rs`
- `src/composer.rs`
- `src/feed.rs`
- `src/icons.rs`
- `src/links.rs`
- `src/main.rs`
- `src/mem.rs`
- `src/message.rs`
- `src/message_menu.rs`
- `src/rail.rs`
- `src/shell.rs`
- `src/sidebar.rs`
- `src/taskbar.rs`
- `src/theme.rs`

## Where new code goes
- Chat/feed/sidebar rendering: `src/feed.rs` and `src/sidebar.rs`.
- Input and shell state mapping: `src/composer.rs`, `src/message.rs`, and `src/shell.rs`.
- Shared visual tokens and assets: `src/theme.rs` and `src/icons.rs`.
- Windows integration: platform-specific code in the existing UI modules.

## Invariants
- Views render `State`; callbacks emit `Message`/`UserAction` and do no I/O, decoding, or network calls ([../../AGENTS.md](../../AGENTS.md), Architecture).
- Keep the UI as Iced rendering only ([../../ARCHITECTURE.md](../../ARCHITECTURE.md), Workspace).
- Unsafe code belongs only in the Windows module (requested constraint; see the owner decision below).

## Leave alone
- Do not move protocol, async network, file decoding, or blocking work into views or callbacks.
- `unsafe` is currently in Windows-gated code in `src/links.rs`, `src/mem.rs`, and `src/taskbar.rs`; no module named `windows` exists in this crate.
OWNER DECISION: confirm whether to consolidate those Windows-specific blocks into one `windows` module before treating that boundary as enforced.

## How to test this crate
`cargo test -p tg-ui`
