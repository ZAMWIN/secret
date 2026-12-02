//! Opt-in timing diagnostics shared by the Telegram adapter and application.

use std::{ffi::OsStr, sync::OnceLock, time::Instant};

static ENABLED: OnceLock<bool> = OnceLock::new();

/// Start a timing sample when `TG_RS_PERF=1` is set.
pub fn start() -> Option<Instant> {
    enabled().then(Instant::now)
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

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::enabled_value;

    #[test]
    fn timing_flag_starts_only_for_exact_one() {
        assert!(enabled_value(Some(OsStr::new("1"))));
        assert!(!enabled_value(None));
        assert!(!enabled_value(Some(OsStr::new("0"))));
        assert!(!enabled_value(Some(OsStr::new("true"))));
    }
}
