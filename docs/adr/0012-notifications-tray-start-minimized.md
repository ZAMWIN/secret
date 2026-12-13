# ADR 0012 — system notifications, tray, start minimized

Status: accepted by owner direction, 2026-12-12 (FINISH-1 item 8:
"ADR first if new dependencies/unsafe are needed; do not implement
blindly"). Owner delegated the remaining open decisions on 2026-12-12
("доделывай их всех, с 7 по 10").

## Context

FINISH-1 item 8 groups three Windows-shell features: system
notifications for incoming messages, a tray icon, and start-minimized.
The first two need new Win32 surface (`Shell_NotifyIconW` tray icon +
balloon tips, a message-only window, icon lifetime management) beyond
the existing taskbar overlay (`crates/tg-ui/src/taskbar.rs`). Tray
interaction (click/menu) also needs a channel back into the iced event
loop, which iced 0.14 does not expose directly to arbitrary Win32
threads. Start-minimized needs no new dependency: iced 0.14 ships
`window::minimize(id, bool)` as a task operation.

## Decision (phased)

**Phase 1 (this slice): start-minimized.**
`TG_RS_START_MINIMIZED=1` (exact value, same opt-in pattern as
`TG_TD_USE_TEST_DC`) minimizes the main window once, right after the
login step reaches `LoggedIn`. No preference persistence, no new
dependency, no unsafe code. Rationale for env-only: it matches the
existing runtime-env configuration style (proxy, test DC) and avoids
persisting a surprising "always start minimized" default.

**Phase 2 (implemented 2026-12-13, owner live verification pending
per the owner's "do all tracks, I will look later" direction):
tray + balloons.** Implementation as designed below, with the
tokio-mpsc bridge chosen over interaction-free: `tray.rs` message
thread forwards clicks via `tokio::sync::mpsc` consumed by the
shell subscription (`TrayClicked` unminimizes), focus comes from
iced window events, and muted chats are skipped client-side (ADR
open point resolved conservatively). Unverified live: icon
appearance/click restore/balloon rendering on the owner's machine —
tracked Manual-pending in PROGRESS.md.
Design, to be implemented only with a live verification loop on the
owner's machine (test DC is sufficient — mock smoke cannot exercise
Win32 tray state):

- New `crates/tg-ui/src/tray.rs` (Windows-gated, like `taskbar.rs`):
  message-only window + `Shell_NotifyIconW` icon (NIF_ICON | NIF_TIP |
  NIF_MESSAGE), every unsafe block with a `// SAFETY:` comment per
  AUDIT A12 rules. Icon added when the session reaches Ready, removed
  on close (and best-effort on logout reset).
- Balloon (`NIF_INFO`) on incoming live messages while the window is
  unfocused — needs focus tracking first (iced window events); until
  focus tracking exists, notify only for messages in non-selected
  chats. Balloon text: sender/chat title + one-line preview, already
  public `State` data; never message bodies beyond the existing
  sidebar one-line preview rules.
- Tray click/menu (Show/Hide/Quit): Win32 callback messages arrive on
  the tray window's thread; bridge them into iced via a
  `tokio::sync::mpsc` consumed by the shell subscription, or keep
  phase 2 interaction-free (icon + balloons only) if that bridge
  proves disproportionate. Decide with measurements, not upfront.
- No new crate dependency: the existing Windows-gated `windows`
  dependency in tg-ui already enables `Win32_UI_Shell`,
  `Win32_UI_WindowsAndMessaging`, `Win32_Graphics_Gdi` and
  `Win32_Foundation` (the exact features `taskbar.rs` uses).

Rejected for now: a notifications crate (new dependency without need),
and implementing tray blind (unverifiable unsafe Win32 lifetime/icon
code; a stuck or zombie tray icon is worse than none).

## Consequences

- Start-minimized is available immediately and testable offline
  (parser + login-transition wiring); the minimize itself is
  Manual-pending on the owner's machine.
- Tray/balloons remain future work with a concrete, bounded design
  above; FINISH-1 item 8 is not fully closed until phase 2 lands.
- The unsafe-consolidation question (DECISIONS.md, deferred 2026-12-12)
  reopens naturally in phase 2: if `tray.rs` adds a fourth unsafe site,
  consolidating `links`/`mem`/`taskbar`/`tray` into one `windows`
  module should be decided in that slice.

## Open points for phase 2

- Focus tracking source in iced 0.14 (window events subscription) and
  its cost when idle.
- Tray callback → iced message bridge shape.
- Whether balloons should respect per-chat mute on the client side in
  addition to server mute (server already suppresses muted chats'
  notifications in `State`; verify live).
