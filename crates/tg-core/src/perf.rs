//! Opt-in timing diagnostics shared by the Telegram adapter and application.
//!
//! `TG_RS_PERF=1` enables two kinds of lines on the `tg_rs::perf` target:
//! [`record`] logs the duration of one operation, and [`mark`]/[`mark_once`]
//! log startup phases relative to the process clock started by
//! [`start_clock`]. Only static event names and milliseconds are logged.

use std::{
    ffi::OsStr,
    sync::{Mutex, OnceLock},
    time::Instant,
};

static ENABLED: OnceLock<bool> = OnceLock::new();
static ORIGIN: OnceLock<Instant> = OnceLock::new();
static MARKS: OnceLock<Mutex<Vec<&'static str>>> = OnceLock::new();

/// Start a timing sample when `TG_RS_PERF=1` is set.
pub fn start() -> Option<Instant> {
    enabled().then(Instant::now)
}

/// Start the process clock that [`mark`] measures against.
///
/// Call once from the entry point; later calls keep the first origin.
pub fn start_clock() {
    if enabled() {
        let _ = ORIGIN.get_or_init(Instant::now);
    }
}

/// Log one startup phase with the time since the process clock started.
pub fn mark(event: &'static str) {
    if !enabled() {
        return;
    }
    let origin = *ORIGIN.get_or_init(Instant::now);
    tracing::info!(
        target: "tg_rs::perf",
        event,
        elapsed_ms = origin.elapsed().as_secs_f64() * 1_000.0,
        "startup phase"
    );
}

/// Log one startup phase at most once per process.
pub fn mark_once(event: &'static str) {
    if !enabled() {
        return;
    }
    let marks = MARKS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut marks) = marks.lock() {
        if insert_once(&mut marks, event) {
            mark(event);
        }
    }
}

/// Whether timing diagnostics are enabled for this process.
fn enabled() -> bool {
    *ENABLED.get_or_init(|| enabled_value(std::env::var_os("TG_RS_PERF").as_deref()))
}

/// Log elapsed time for one static diagnostic event, without request data.
pub fn record(event: &'static str, started: Option<Instant>) {
    if let Some(started) = started {
        tracing::info!(
            target: "tg_rs::perf",
            event,
            elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0,
            "performance timing"
        );
    }
}

fn enabled_value(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new("1"))
}

/// Record `event` unless it was already recorded; true when it is new.
fn insert_once(marks: &mut Vec<&'static str>, event: &'static str) -> bool {
    if marks.contains(&event) {
        false
    } else {
        marks.push(event);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{enabled_value, insert_once};

    #[test]
    fn timing_flag_starts_only_for_exact_one() {
        assert!(enabled_value(Some(OsStr::new("1"))));
        assert!(!enabled_value(None));
        assert!(!enabled_value(Some(OsStr::new("0"))));
        assert!(!enabled_value(Some(OsStr::new("true"))));
    }

    #[test]
    fn a_phase_mark_is_logged_once_per_event() {
        let mut marks = Vec::new();
        assert!(insert_once(&mut marks, "window_opened"));
        assert!(!insert_once(&mut marks, "window_opened"));
        assert!(insert_once(&mut marks, "first_dialogs"));
        assert!(!insert_once(&mut marks, "first_dialogs"));
        assert_eq!(marks, vec!["window_opened", "first_dialogs"]);
    }
}
