//! Dialog-list and bubble date labels.
//!
//! Ported from Telegram Desktop: `ui/text/format_values.cpp`
//! `Ui::FormatDialogsDate` (GPLv3). The local-offset wrapper is our extension.
//!
//! The core function works purely in UTC. `format_dialog_date_at` applies a
//! local UTC offset first, so the UI can show the user's clock while the pure
//! algorithm stays deterministic and testable.

const SECONDS_PER_DAY: i64 = 86_400;
/// tdesktop keeps a clock for this window even across midnight.
const RECENTLY_SECONDS: u64 = 20 * 3600;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/// Full English month names, as the language pack's `MonthDay` values.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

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

/// Format a UTC timestamp relative to `now`: `HH:MM` today or within 20 hours,
/// a short weekday within a week, otherwise `DD.MM.YY`.
#[must_use]
pub fn format_dialog_date(ts: i64, now: i64) -> String {
    let day = ts.div_euclid(SECONDS_PER_DAY);
    let seconds_of_day = ts.rem_euclid(SECONDS_PER_DAY);
    let today = now.div_euclid(SECONDS_PER_DAY);
    let hours = seconds_of_day / 3600;
    let minutes = (seconds_of_day % 3600) / 60;
    let time = format!("{hours:02}:{minutes:02}");

    // tdesktop keeps the clock for the same day and for anything within a
    // 20-hour window, so a message from 23:59 still reads as a time at 00:01.
    if day == today || ts.abs_diff(now) < RECENTLY_SECONDS {
        return time;
    }
    if today.abs_diff(day) < 7 {
        return WEEKDAYS[(day + 4).rem_euclid(7) as usize].to_string();
    }
    let (year, month, month_day) = civil_from_days(day);
    format!("{month_day:02}.{month:02}.{:02}", year.rem_euclid(100))
}

/// Like [`format_dialog_date`], but shifts both timestamps by a local UTC
/// offset (seconds east of UTC) before formatting.
#[must_use]
pub fn format_dialog_date_at(ts: i64, now: i64, tz_offset_seconds: i32) -> String {
    let offset = i64::from(tz_offset_seconds);
    format_dialog_date(ts.saturating_add(offset), now.saturating_add(offset))
}

/// Reusable formatter bound to one local UTC offset.#[derive(Debug, Clone, Copy, `PartialEq`, Eq)]
pub struct DateFormatter {
    /// Seconds east of UTC, typically from `chrono::Local`.
    pub tz_offset_seconds: i32,
}

impl DateFormatter {
    /// Create a formatter for the given offset.
    #[must_use]
    pub const fn new(tz_offset_seconds: i32) -> Self {
        Self { tz_offset_seconds }
    }

    /// Format one timestamp relative to `now` in local time.
    #[must_use]
    pub fn format(&self, ts: i64, now: i64) -> String {
        format_dialog_date_at(ts, now, self.tz_offset_seconds)
    }
}

/// Format a day separator as Telegram Desktop's `langDayOfMonthFull` does.
///
/// The label is `Month day`; a year is appended only when the date is far from
/// `now` (another year by more than one, or an adjacent year more than three
/// months away), so nearby dates stay short.
#[must_use]
pub fn format_day_separator(ts: i64, now: i64) -> String {
    let day = ts.div_euclid(SECONDS_PER_DAY);
    let today = now.div_euclid(SECONDS_PER_DAY);
    let (year, month, month_day) = civil_from_days(day);
    let (current_year, current_month, _) = civil_from_days(today);
    let name = MONTHS[(month as usize).saturating_sub(1).min(MONTHS.len() - 1)];
    if year != current_year && date_is_far(year, month, current_year, current_month) {
        format!("{name} {month_day}, {year}")
    } else {
        format!("{name} {month_day}")
    }
}

/// tdesktop's `langDateMaybeWithYear` distance rule.
fn date_is_far(year: i64, month: u32, current_year: i64, current_month: u32) -> bool {
    let year_is_much_greater = |later: i64, earlier: i64| later > earlier + 1;
    let month_is_much_greater = |year: i64, month: u32, other_year: i64, other_month: u32| {
        year == other_year + 1 && i64::from(month) + 12 > i64::from(other_month) + 3
    };
    year_is_much_greater(year, current_year)
        || year_is_much_greater(current_year, year)
        || month_is_much_greater(year, month, current_year, current_month)
        || month_is_much_greater(current_year, current_month, year, month)
}

/// Like [`format_day_separator`], shifting both timestamps by a local offset.
#[must_use]
pub fn format_day_separator_at(ts: i64, now: i64, tz_offset_seconds: i32) -> String {
    let offset = i64::from(tz_offset_seconds);
    format_day_separator(ts.saturating_add(offset), now.saturating_add(offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries() {
        // 23:59 on Sunday, one minute before the Monday that follows.
        assert_eq!(format_dialog_date(1_704_153_540, 1_704_153_660), "23:59");
        assert_eq!(format_dialog_date(1_704_153_660, 1_704_153_660), "00:01");
        assert_eq!(format_dialog_date(-1, 0), "23:59");
        assert_eq!(
            format_dialog_date(1_704_067_200, 1_704_067_200 + 7 * SECONDS_PER_DAY),
            "01.01.24"
        );
    }

    #[test]
    fn the_twenty_hour_window_ends_before_a_weekday() {
        let now = 1_704_153_660;
        let inside = now - i64::try_from(RECENTLY_SECONDS).unwrap_or(i64::MAX) + 1;
        let outside = now - i64::try_from(RECENTLY_SECONDS + 1).unwrap_or(i64::MAX);
        assert_eq!(format_dialog_date(inside, now), "04:01");
        assert_eq!(format_dialog_date(outside, now), "Mon");
        // A future timestamp outside the window falls back like a past one.
        assert_eq!(format_dialog_date(now + 6 * SECONDS_PER_DAY, now), "Mon");
        assert_eq!(
            format_dialog_date(now + 8 * SECONDS_PER_DAY, now),
            "10.01.24"
        );
    }

    #[test]
    fn local_offset_changes_the_day() {
        let ts = 1_704_067_200 + 2 * 3600; // 2024-01-01 02:00 UTC
        let now = ts + 3600;
        assert_eq!(format_dialog_date(ts, now), "02:00");
        // One hour apart is inside the 20-hour window, so it stays a clock even
        // though the local offset moves it to the previous day.
        assert_eq!(format_dialog_date_at(ts, now, -3 * 3600), "23:00");
        assert_eq!(DateFormatter::new(-3 * 3600).format(ts, now), "23:00");
    }

    #[test]
    fn leap_day_and_extreme_inputs() {
        let ts = 1_709_208_000;
        assert_eq!(format_dialog_date(ts, ts + 7 * SECONDS_PER_DAY), "29.02.24");
        let _ = format_dialog_date(i64::MIN, i64::MAX);
    }

    #[test]
    fn day_separator_names_the_month_and_day() {
        let jan1_2024 = 1_704_067_200;
        assert_eq!(format_day_separator(jan1_2024, jan1_2024), "January 1");
        // Same year: no year, even months apart.
        assert_eq!(
            format_day_separator(jan1_2024, jan1_2024 + 31 * SECONDS_PER_DAY),
            "January 1"
        );
    }

    #[test]
    fn day_separator_adds_the_year_only_when_far() {
        let jan1_2024 = 1_704_067_200;
        let jan1_2025 = jan1_2024 + 366 * SECONDS_PER_DAY;
        let jan1_2026 = jan1_2025 + 365 * SECONDS_PER_DAY;
        // Adjacent year but more than three months away.
        assert_eq!(
            format_day_separator(jan1_2024, jan1_2025),
            "January 1, 2024"
        );
        // Two years apart.
        assert_eq!(
            format_day_separator(jan1_2024, jan1_2026),
            "January 1, 2024"
        );
        // The same date in a far future year keeps its own year.
        assert_eq!(
            format_day_separator(jan1_2026, jan1_2024),
            "January 1, 2026"
        );
    }

    #[test]
    fn day_separator_uses_the_local_offset() {
        let late = 1_704_067_200 + 23 * 3600 + 1800; // 23:30 UTC on January 1
        assert_eq!(format_day_separator(late, late), "January 1");
        assert_eq!(format_day_separator_at(late, late, 3600), "January 2");
    }
}
