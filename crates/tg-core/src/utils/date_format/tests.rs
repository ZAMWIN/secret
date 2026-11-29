//! Characterization tests for the Telegram Desktop date-label port.

use chrono::{DateTime, Local, TimeZone as _};

use crate::utils::date_format::{
    format_date_at, format_day_separator_at, format_dialogs_date_at, format_time, weekday_name,
};

fn local(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Local> {
    Local
        .with_ymd_and_hms(year, month, day, hour, minute, 0)
        .single()
        .expect("valid local time")
}

fn stamp(time: DateTime<Local>) -> i32 {
    time.timestamp().try_into().expect("timestamp fits i32")
}

#[test]
fn today_shows_local_hh_mm() {
    let now = local(2026, 11, 27, 15, 42);
    let message = local(2026, 11, 27, 9, 5);
    assert_eq!(format_date_at(stamp(message), now), "09:05");
}

#[test]
fn yesterday_shows_yesterday() {
    let now = local(2026, 11, 27, 15, 42);
    let message = local(2026, 11, 26, 23, 30);
    assert_eq!(format_date_at(stamp(message), now), "Вчера");
}

#[test]
fn this_week_shows_weekday() {
    let now = local(2026, 11, 29, 12, 0);
    let monday = local(2026, 11, 23, 8, 15);
    assert_eq!(weekday_name(monday.date_naive()), "Понедельник");
    assert_eq!(format_date_at(stamp(monday), now), "Понедельник");
}

#[test]
fn older_date_shows_dd_mm_yyyy() {
    let now = local(2026, 11, 27, 15, 42);
    let message = local(2026, 10, 2, 8, 15);
    assert_eq!(format_date_at(stamp(message), now), "02.10.2026");
}

#[test]
fn future_date_is_not_labelled_as_today() {
    let now = local(2026, 11, 27, 15, 42);
    let message = local(2026, 11, 28, 9, 0);
    assert_eq!(format_date_at(stamp(message), now), "Суббота");
}

#[test]
fn time_is_rendered_in_the_local_timezone() {
    let message = local(2026, 11, 27, 9, 5);
    assert_eq!(format_time(stamp(message)), "09:05");
}

#[test]
fn missing_timestamp_has_no_label() {
    let now = local(2026, 11, 27, 15, 42);
    assert_eq!(format_date_at(0, now), "");
    assert_eq!(format_dialogs_date_at(0, now), "");
}

#[test]
fn dialogs_date_keeps_the_twenty_hour_window() {
    let now = local(2026, 11, 27, 10, 0);
    let late_yesterday = local(2026, 11, 26, 20, 0);
    assert_eq!(format_dialogs_date_at(stamp(late_yesterday), now), "20:00");
}

#[test]
fn day_separator_names_today_yesterday_and_a_date() {
    let now = local(2026, 11, 27, 15, 42);
    assert_eq!(
        format_day_separator_at(stamp(local(2026, 11, 27, 9, 0)), now),
        "Сегодня"
    );
    assert_eq!(
        format_day_separator_at(stamp(local(2026, 11, 26, 23, 30)), now),
        "Вчера"
    );
    assert_eq!(
        format_day_separator_at(stamp(local(2026, 11, 25, 12, 0)), now),
        "25 ноября"
    );
    assert_eq!(format_day_separator_at(0, now), "");
}

#[test]
fn dialogs_date_falls_back_to_weekday_and_date() {
    let now = local(2026, 11, 27, 10, 0);
    let monday = local(2026, 11, 23, 8, 15);
    let old = local(2026, 9, 1, 8, 15);
    assert_eq!(format_dialogs_date_at(stamp(monday), now), "Понедельник");
    assert_eq!(format_dialogs_date_at(stamp(old), now), "01.09.2026");
}
