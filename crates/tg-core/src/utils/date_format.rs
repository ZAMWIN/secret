//! Date and time labels for dialogs and message bubbles.
//!
//! Ported from Telegram Desktop's `Ui::FormatDialogsDate` and
//! `Api::FormatReadDate`: recent moments use a short time, the next day gets a
//! named label, the rest of the week gets a weekday, and older dates use a
//! numeric date. All conversion happens in the local time zone.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone as _};

#[cfg(test)]
mod tests;

/// Weekday names in Monday-first order, matching `langDayOfWeek` indices.
const WEEKDAYS: [&str; 7] = [
    "Понедельник",
    "Вторник",
    "Среда",
    "Четверг",
    "Пятница",
    "Суббота",
    "Воскресенье",
];

/// Time window during which tdesktop keeps showing a clock instead of a day.
const RECENTLY_SECONDS: i64 = 20 * 60 * 60;

/// Parse a Telegram `date` field as a local timestamp.
fn local_time(timestamp: i32) -> Option<DateTime<Local>> {
    (timestamp != 0)
        .then(|| Local.timestamp_opt(i64::from(timestamp), 0).single())
        .flatten()
}

/// Weekday name for `date`, as `langDayOfWeek` returns it.
#[must_use]
pub fn weekday_name(date: NaiveDate) -> &'static str {
    WEEKDAYS[date.weekday().num_days_from_monday() as usize]
}

/// `HH:MM` in the user's local time zone, replacing the old UTC arithmetic.
#[must_use]
pub fn format_time(timestamp: i32) -> String {
    match local_time(timestamp) {
        Some(time) => time.format("%H:%M").to_string(),
        None => String::new(),
    }
}

/// Label for a message bubble relative to `now`.
///
/// Today is a clock, yesterday is named, the current week is a weekday and
/// older dates are `DD.MM.YYYY`, as required by the chat pane.
#[must_use]
pub fn format_date_at(timestamp: i32, now: DateTime<Local>) -> String {
    let Some(when) = local_time(timestamp) else {
        return String::new();
    };
    let today = now.date_naive();
    let day = when.date_naive();
    if day == today {
        return format_time(timestamp);
    }
    if day == today - Duration::days(1) {
        return "Вчера".to_owned();
    }
    if (day - today).num_days().abs() < 7 {
        return weekday_name(day).to_owned();
    }
    when.format("%d.%m.%Y").to_string()
}

/// [`format_date_at`] against the current local clock.
#[must_use]
pub fn format_date(timestamp: i32) -> String {
    format_date_at(timestamp, Local::now())
}

/// Label for the dialog list: anything in the last 20 hours is a clock,
/// the rest of the week is a weekday, and older dates are numeric.
#[must_use]
pub fn format_dialogs_date_at(timestamp: i32, now: DateTime<Local>) -> String {
    let Some(when) = local_time(timestamp) else {
        return String::new();
    };
    let recent = (when.timestamp() - now.timestamp()).abs() < RECENTLY_SECONDS;
    if when.date_naive() == now.date_naive() || recent {
        return format_time(timestamp);
    }
    let days = (when.date_naive() - now.date_naive()).num_days().abs();
    if days < 7 {
        return weekday_name(when.date_naive()).to_owned();
    }
    when.format("%d.%m.%Y").to_string()
}

/// [`format_dialogs_date_at`] against the current local clock.
#[must_use]
pub fn format_dialogs_date(timestamp: i32) -> String {
    format_dialogs_date_at(timestamp, Local::now())
}

/// Russian genitive month names used by feed day separators.
const MONTHS: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

/// Label for a day separator above the first message of that day.
#[must_use]
pub fn format_day_separator_at(timestamp: i32, now: DateTime<Local>) -> String {
    let Some(when) = local_time(timestamp) else {
        return String::new();
    };
    let today = now.date_naive();
    let day = when.date_naive();
    if day == today {
        return "Сегодня".to_owned();
    }
    if day == today - Duration::days(1) {
        return "Вчера".to_owned();
    }
    format!("{} {}", day.day(), MONTHS[(day.month() - 1) as usize])
}

/// [`format_day_separator_at`] against the current local clock.
#[must_use]
pub fn format_day_separator(timestamp: i32) -> String {
    format_day_separator_at(timestamp, Local::now())
}
