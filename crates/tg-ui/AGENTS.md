# tg-ui

## Responsibility
Iced shell and rendering of app snapshots; converts UI input into `UserAction`.

## Real modules
- `src/lib.rs`
- `src/avatar.rs`
- `src/composer.rs`
- `src/console.rs` — in release builds, hides the console window when the client owns it alone.
- `src/controls.rs`
- `src/feed.rs`
- `src/feed/cards.rs` — structured message rows and poll selections.
- `src/feed/viewport.rs` — bottom-relative row ranges, preview priority and jump offsets.
- `src/feed/window.rs` — Iced row measurement and reuse. `window/jump.rs` measures the destination before a jump; `window/tests.rs` exercises native scrolling headlessly.
- `src/graphics.rs` — renderer and wgpu API selection, startup fallback and active compositor diagnostics.
- `src/icons.rs`
- `src/links.rs`
- `src/mem.rs`
- `src/message.rs`
- `src/message_menu.rs`
- `src/proxy_link.rs` — parse Telegram proxy invitations locally before opening the confirmation form.
- `src/rail.rs`
- `src/shell.rs`
- `src/sidebar.rs`
- `src/taskbar.rs`
- `src/theme.rs`
- `src/tray.rs`
- `src/icons_td_generated.rs`

## Where new code goes
- Chat/feed/sidebar rendering: `src/feed.rs` and `src/sidebar.rs`.
- Input and shell state mapping: `src/composer.rs`, `src/message.rs`, and `src/shell.rs`.
- Shared visual tokens and assets: `src/theme.rs` and `src/icons.rs`.
- Shared modal controls (toggle/checkbox/slider): `src/controls.rs`; tinted tdesktop icon table is generated (`src/icons_td_generated.rs`, via `tools/generate-td-icons.ps1`).
- Windows integration: platform-specific code in the existing UI modules; tray icon/balloons in `src/tray.rs` (Windows-gated unsafe with `// SAFETY:` per block).

## Invariants
- Views render `State`; callbacks emit `Message`/`UserAction` and do no I/O, decoding, or network calls ([../../AGENTS.md](../../AGENTS.md), Architecture).
- Keep the UI as Iced rendering only ([../../docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md), Workspace).
- Unsafe code is Windows-gated in `src/console.rs`, `src/links.rs`, `src/mem.rs`, `src/taskbar.rs` and `src/tray.rs`. Every unsafe block needs a `// SAFETY:` comment explaining its invariants.

## Leave alone
- Do not move protocol, async network, file decoding, or blocking work into views or callbacks.

OWNER DECISION: Consolidate these calls into a single `windows` module later?

## How to test this crate
`cargo test -p tg-ui`
