# ADR 0012 — system notifications, tray, start minimized

Status: accepted 2026-12-12. Both phases implemented. See the
[verification matrix](../FEATURES.md) for live checks.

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

**Phase 1: start minimized.**
`TG_RS_START_MINIMIZED=1` (exact value, same opt-in pattern as
`TG_TD_USE_TEST_DC`) minimizes the main window once, right after the
login step reaches `LoggedIn`. No preference persistence, no new
dependency, no unsafe code. Rationale for env-only: it matches the
existing runtime-env configuration style (proxy, test DC) and avoids
persisting a surprising "always start minimized" default.

**Phase 2: tray and balloons (2026-12-13).** A dedicated Windows thread
owns a message-only window and registers an icon with `Shell_NotifyIconW`.
The callback sends clicks through `tokio::sync::mpsc` to an Iced subscription.
`TrayClicked` restores the main window. Iced focus events and chat mute
settings determine whether to show a balloon. The existing Windows bindings
cover the required shell, window and GDI operations.

The shell subscribes even when the icon starts disabled. The event channel
survives toggles. Release the last icon handle when disabling it or after
pending writes finish on close. Send `WM_CLOSE` to the hidden window so
its `WM_DESTROY` handler terminates the message loop.

## Consequences

- The app remains usable if shell registration fails.
- Mock mode skips tray registration. Windows shell integration requires
  manual verification, including clicks, notifications and icon removal.
- The [platform boundary](../ARCHITECTURE.md#unsafe-code) lists the Win32
  modules and the outstanding consolidation decision.
