//! Dialog-list and bubble date labels.
//!
//! Ported from Telegram Desktop: `ui/text/format_values.cpp`
//! `Ui::FormatDialogsDate` (GPLv3). The local-offset wrapper is our extension.
//!
//! The core function works purely in UTC. `format_dialog_date_at` applies a
//! local UTC offset first, so the UI can show the user's clock while the pure
//! algorithm stays deterministic and testable.

const SECONDS_PER_DAY: i64 = 86_400;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// Convert days since 1970-01-01 to a `(year, month, day)` triple.
///
/// Howard Hinnant's civil-from-days algorithm; Euclidean division keeps
/// pre-1970 dates correct.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

/// Format a UTC timestamp relative to `now`: `HH:MM` today or in the future,
/// a short weekday for 1–6 days ago, otherwise `DD.MM.YY`.
pub fn format_dialog_date(ts: i64, now: i64) -> String {
    let day = ts.div_euclid(SECONDS_PER_DAY);
    let seconds_of_day = ts.rem_euclid(SECONDS_PER_DAY);
    let today = now.div_euclid(SECONDS_PER_DAY);
    let hours = seconds_of_day / 3600;
    let minutes = (seconds_of_day % 3600) / 60;
    let time = format!("{hours:02}:{minutes:02}");

    if ts > now || day == today {
        return time;
    }
    let days_ago = today.saturating_sub(day);
    if (1..=6).contains(&days_ago) {
        return WEEKDAYS[(day + 4).rem_euclid(7) as usize].to_string();
    }
    let (year, month, month_day) = civil_from_days(day);
    format!("{month_day:02}.{month:02}.{:02}", year.rem_euclid(100))
}

/// Like [`format_dialog_date`], but shifts both timestamps by a local UTC
/// offset (seconds east of UTC) before formatting.
pub fn format_dialog_date_at(ts: i64, now: i64, tz_offset_seconds: i32) -> String {
    let offset = i64::from(tz_offset_seconds);
    format_dialog_date(ts.saturating_add(offset), now.saturating_add(offset))
}

/// Reusable formatter bound to one local UTC offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateFormatter {
    /// Seconds east of UTC, typically from `chrono::Local`.
    pub tz_offset_seconds: i32,
}

impl DateFormatter {
    /// Create a formatter for the given offset.
    pub fn new(tz_offset_seconds: i32) -> Self {
        Self { tz_offset_seconds }
    }

    /// Format one timestamp relative to `now` in local time.
    pub fn format(&self, ts: i64, now: i64) -> String {
        format_dialog_date_at(ts, now, self.tz_offset_seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries() {
        assert_eq!(format_dialog_date(1_704_153_540, 1_704_153_660), "Mon");
        assert_eq!(format_dialog_date(1_704_153_660, 1_704_153_660), "00:01");
        assert_eq!(format_dialog_date(-1, 0), "Wed");
        assert_eq!(
            format_dialog_date(1_704_067_200, 1_704_067_200 + 7 * SECONDS_PER_DAY),
            "01.01.24"
        );
    }

    #[test]
    fn local_offset_changes_the_day() {
        let ts = 1_704_067_200 + 2 * 3600; // 2024-01-01 02:00 UTC
        let now = ts + 3600;
        assert_eq!(format_dialog_date(ts, now), "02:00");
        assert_eq!(format_dialog_date_at(ts, now, -3 * 3600), "Sun");
        assert_eq!(DateFormatter::new(-3 * 3600).format(ts, now), "Sun");
    }

    #[test]
    fn leap_day_and_extreme_inputs() {
        let ts = 1_709_208_000;
        assert_eq!(format_dialog_date(ts, ts + 7 * SECONDS_PER_DAY), "29.02.24");
        let _ = format_dialog_date(i64::MIN, i64::MAX);
    }
}
