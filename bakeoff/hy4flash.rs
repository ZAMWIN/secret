//! Pure text-layout helpers for the chat UI (standard library only).
//!
//! A `measure` closure reports the rendered width of a string in abstract
//! pixels. All helpers are deterministic and side-effect free.

/// Greedily wraps `text` so that every produced line satisfies
/// `measure(line) <= max_width`.
///
/// - Paragraphs are split on `'\n'`; empty paragraphs stay empty lines.
/// - Words are joined by a single space and trailing spaces are never left
///   behind; a word that fits whole is never broken.
/// - A word wider than `max_width` is cut on `char` boundaries into segments
///   each measuring at most `max_width`.
/// - An empty input yields `vec![""]`; `max_width == 0` is treated as `1`.
/// - Every word width is measured once and cached; only candidate lines are
///   measured afterwards.
pub fn wrap_text(text: &str, max_width: u32, measure: impl Fn(&str) -> u32) -> Vec<String> {
    let max_width = max_width.max(1);
    let mut lines = Vec::new();

    for paragraph in text.split('\n') {
        let words: Vec<&str> = paragraph.split_whitespace().collect();
        if words.is_empty() {
            lines.push(String::new());
            continue;
        }

        let widths: Vec<u32> = words.iter().map(|word| measure(word)).collect();
        let mut current = String::new();

        for (word, &word_width) in words.iter().zip(widths.iter()) {
            if word_width > max_width {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                lines.extend(split_long_word(word, max_width, &measure));
                continue;
            }
            if current.is_empty() {
                current.push_str(word);
                continue;
            }
            let mut candidate = String::with_capacity(current.len() + 1 + word.len());
            candidate.push_str(&current);
            candidate.push(' ');
            candidate.push_str(word);
            if measure(&candidate) <= max_width {
                current = candidate;
            } else {
                lines.push(std::mem::take(&mut current));
                current.push_str(word);
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}

/// Cuts one over-wide word into segments that each fit `max_width`.
///
/// Segmentation happens strictly on `char` boundaries. A single character
/// wider than `max_width` cannot be split further, so it is emitted whole.
fn split_long_word(word: &str, max_width: u32, measure: &impl Fn(&str) -> u32) -> Vec<String> {
    let mut segments = Vec::new();
    let mut segment = String::new();

    for ch in word.chars() {
        let mut candidate = segment.clone();
        candidate.push(ch);
        if measure(&candidate) <= max_width {
            segment = candidate;
            continue;
        }
        if !segment.is_empty() {
            segments.push(std::mem::take(&mut segment));
        }
        let mut single = String::new();
        single.push(ch);
        if measure(&single) <= max_width {
            segment = single;
        } else {
            segments.push(single);
        }
    }
    if !segment.is_empty() {
        segments.push(segment);
    }
    segments
}

/// Computes a clamped bubble width in abstract pixels.
///
/// The cap is `min(480, chat_width - 96)` and the floor is `min(120, cap)`.
/// Text is wrapped at `cap - 24`, the widest resulting line is the natural
/// width, and `natural + 24` is clamped into `[floor, cap]`.
pub fn bubble_width(text: &str, chat_width: u32, measure: impl Fn(&str) -> u32) -> u32 {
    let upper = 480u32.min(chat_width.saturating_sub(96));
    let lower = 120u32.min(upper);
    let content_width = upper.saturating_sub(24);
    let lines = wrap_text(text, content_width, &measure);
    let natural = lines.iter().map(|line| measure(line)).max().unwrap_or(0);
    natural.saturating_add(24).clamp(lower, upper)
}

/// Converts days since 1970-01-01 into a UTC `(year, month, day)` triple.
///
/// Howard Hinnant's civil-from-days algorithm; Euclidean division keeps
/// pre-1970 dates correct.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = mp + if mp < 10 { 3 } else { -9 }; // [1, 12]
    (y + i64::from(m <= 2), m as u32, d as u32)
}

/// Formats a dialog-list timestamp as `HH:MM`, a weekday, or `DD.MM.YY`.
///
/// Everything is computed in UTC without external crates. Future timestamps
/// and timestamps before 1970 are handled correctly.
pub fn format_dialog_date(ts: i64, now: i64) -> String {
    const SECONDS_PER_DAY: i64 = 86_400;
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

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

#[cfg(test)]
mod tests {
    use super::*;

    /// Test measure: ten abstract pixels per Unicode scalar value.
    fn px(s: &str) -> u32 {
        s.chars().count() as u32 * 10
    }

    #[test]
    fn empty_text_is_one_empty_line() {
        assert_eq!(wrap_text("", 80, px), vec![""]);
    }

    #[test]
    fn single_long_word_is_split_by_characters() {
        assert_eq!(
            wrap_text("abcdefghij", 30, px),
            vec!["abc", "def", "ghi", "j"]
        );
    }

    #[test]
    fn long_url_is_split_and_preserved() {
        let url = "https://example.com/very/long/path";
        let lines = wrap_text(url, 40, px);
        assert!(lines.iter().all(|line| px(line) <= 40));
        assert_eq!(lines.concat(), url);
    }

    #[test]
    fn consecutive_newlines_keep_empty_paragraphs() {
        assert_eq!(wrap_text("a\n\n\nb", 80, px), vec!["a", "", "", "b"]);
    }

    #[test]
    fn cjk_wraps_on_char_boundaries() {
        assert_eq!(
            wrap_text("中文测试中文测试", 40, px),
            vec!["中文测试", "中文测试"]
        );
    }

    #[test]
    fn emoji_wraps_on_char_boundaries() {
        assert_eq!(wrap_text("😀😀😀😀😀", 20, px), vec!["😀😀", "😀😀", "😀"]);
    }

    #[test]
    fn exact_fit_stays_on_one_line() {
        assert_eq!(wrap_text("abcd efgh", 90, px), vec!["abcd efgh"]);
    }

    #[test]
    fn one_pixel_over_exact_fit_wraps() {
        assert_eq!(wrap_text("abcd efgh", 89, px), vec!["abcd", "efgh"]);
    }

    #[test]
    fn zero_width_is_treated_as_one() {
        assert_eq!(wrap_text("ab", 0, px), vec!["a", "b"]);
        assert_eq!(wrap_text("", 0, px), vec![""]);
    }

    #[test]
    fn greedy_words_leave_no_trailing_spaces() {
        let lines = wrap_text("one two three", 70, px);
        assert_eq!(lines, vec!["one two", "three"]);
        assert!(lines.iter().all(|line| !line.ends_with(' ')));
    }

    #[test]
    fn bubble_width_narrow_chat_is_pinned_to_lower_bound() {
        assert_eq!(bubble_width("hello", 200, px), 104);
    }

    #[test]
    fn bubble_width_wide_chat_uses_lower_bound_for_short_text() {
        assert_eq!(bubble_width("short", 4000, px), 120);
    }

    #[test]
    fn bubble_width_wide_chat_grows_with_long_text() {
        let long = "x".repeat(100);
        assert_eq!(bubble_width(&long, 4000, px), 474);
    }

    #[test]
    fn bubble_width_empty_text_is_lower_bound() {
        assert_eq!(bubble_width("", 4000, px), 120);
    }

    #[test]
    fn date_crossing_midnight() {
        let before = 1_704_153_540; // 2024-01-01 23:59 UTC
        let after = 1_704_153_660; // 2024-01-02 00:01 UTC
        assert_eq!(format_dialog_date(before, before), "23:59");
        assert_eq!(format_dialog_date(before, after), "Mon");
        assert_eq!(format_dialog_date(after, before), "00:01");
    }

    #[test]
    fn date_six_days_twenty_three_hours_is_weekday() {
        let ts = 1_704_067_200; // 2024-01-01 00:00 UTC
        let now = ts + 6 * 86_400 + 23 * 3600;
        assert_eq!(format_dialog_date(ts, now), "Mon");
    }

    #[test]
    fn date_exactly_seven_days_is_numeric() {
        let ts = 1_704_067_200;
        assert_eq!(format_dialog_date(ts, ts + 7 * 86_400), "01.01.24");
    }

    #[test]
    fn date_leap_day_2024() {
        let ts = 1_709_208_000; // 2024-02-29 12:00 UTC
        assert_eq!(format_dialog_date(ts, ts), "12:00");
        assert_eq!(format_dialog_date(ts, ts + 86_400), "Thu");
        assert_eq!(format_dialog_date(ts, ts + 7 * 86_400), "29.02.24");
    }

    #[test]
    fn date_negative_timestamp() {
        assert_eq!(format_dialog_date(-1, -1), "23:59");
        assert_eq!(format_dialog_date(-1, 0), "Wed");
    }

    #[test]
    fn date_future_timestamp_shows_time() {
        let now = 1_704_153_540;
        assert_eq!(format_dialog_date(now + 5 * 86_400, now), "23:59");
    }
}
