//! Console window handling for the desktop binary.
//!
//! The binary keeps the console subsystem so terminal launches show the
//! startup banner and `--mem-report` output. In a release build a double-click
//! from Explorer creates a console window owned by this process alone; it is
//! hidden so the client window is the only one on screen. A console shared
//! with a shell is never touched, and the headless `--mem-report` path keeps
//! its window. Development builds always keep the console for logs.

/// Whether a console with `process_count` attached processes belongs to this
/// process alone and may therefore be hidden.
#[must_use]
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "only Windows hides a console")
)]
fn console_is_owned_alone(process_count: u32) -> bool {
    process_count == 1
}

/// Hide the console window when this process is its only owner.
///
/// Release builds only: a development build keeps its console for logs.
pub fn hide_own_console_window() {
    if cfg!(debug_assertions) {
        return;
    }
    #[cfg(windows)]
    hide_windows_console();
}

#[cfg(windows)]
fn hide_windows_console() {
    use windows::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};

    // SAFETY: both calls are read-only queries on the current process. The
    // returned window handle is used immediately and never stored; `pids` is a
    // live array for the whole call and the API writes at most its length.
    unsafe {
        let window = GetConsoleWindow();
        if window.0.is_null() {
            return;
        }
        let mut pids = [0u32; 2];
        let count = GetConsoleProcessList(&mut pids);
        if console_is_owned_alone(count) {
            let _ = ShowWindow(window, SW_HIDE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_console_shared_with_a_shell_is_never_hidden() {
        assert!(console_is_owned_alone(1));
        assert!(!console_is_owned_alone(2));
        assert!(!console_is_owned_alone(0));
    }
}
