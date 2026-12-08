//! Bakeoff solution for model `iceman`.
//!
//! Provides text wrapping, bubble width calculation, and UTC dialog date formatting
//! using only the Rust standard library.

/// Wraps text to fit within `max_width` using a greedy word-wrapping algorithm.
///
/// Rules:
/// - Splits input by `'\n'`; empty paragraphs are preserved as empty lines.
/// - Wraps greedily by spaces: words are joined with a single space while
///   `measure(line) <= max_width`.
/// - Words that fit entirely are never broken.
/// - Words wider than `max_width` are broken at char boundaries into segments
///   that each measure `<= max_width`.
/// - No trailing spaces are produced.
/// - Empty `text` returns `vec![""]`.
/// - `max_width == 0` is treated as `1`.
///
/// The `measure` callback may be called multiple times; word widths are cached
/// to reduce redundant measurements.
pub fn wrap_text(text: &str, max_width: u32, measure: impl Fn(&str) -> u32) -> Vec<String> {
    let max_width = if max_width == 0 { 1 } else { max_width };

    if text.is_empty() {
        return vec![String::new()];
    }

    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }

        let words: Vec<&str> = paragraph.split(' ').filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            lines.push(String::new());
            continue;
        }

        // Cache word widths to minimize measure calls.
        let word_widths: Vec<u32> = words.iter().map(|w| measure(w)).collect();
        let mut current = String::new();
        let mut current_width: Option<u32> = None;

        for (i, word) in words.iter().enumerate() {
            let ww = word_widths[i];

            if ww > max_width {
                // Flush current line before breaking a long word.
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                    current_width = None;
                }
                let segments = break_word(word, max_width, &measure);
                let seg_count = segments.len();
                for (j, seg) in segments.into_iter().enumerate() {
                    if j + 1 == seg_count {
                        // Last segment may become the start of the next line.
                        current_width = Some(measure(&seg));
                        current = seg;
                    } else {
                        lines.push(seg);
                    }
                }
                continue;
            }

            if current.is_empty() {
                current.push_str(word);
                current_width = Some(ww);
                continue;
            }

            let candidate = format!("{} {}", current, word);
            let cw = measure(&candidate);
            if cw <= max_width {
                current = candidate;
                current_width = Some(cw);
            } else {
                // Flush current line; current_width not needed after flush.
                let _ = current_width;
                lines.push(std::mem::take(&mut current));
                current.push_str(word);
                current_width = Some(ww);
            }
        }

        if !current.is_empty() {
            lines.push(current);
        } else if lines.is_empty() {
            // Should not happen, but keep a stable result.
            lines.push(String::new());
        }
    }

    if lines.is_empty() {
        vec![String::new()]
    } else {
        lines
    }
}

/// Breaks a word that is wider than `max_width` into char-boundary segments.
///
/// Each returned segment has `measure(segment) <= max_width`.
fn break_word(word: &str, max_width: u32, measure: &impl Fn(&str) -> u32) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();

    for ch in word.chars() {
        let mut candidate = current.clone();
        candidate.push(ch);
        if current.is_empty() {
            // Always accept at least one char to guarantee progress.
            current = candidate;
        } else if measure(&candidate) <= max_width {
            current = candidate;
        } else {
            segments.push(current);
            current = ch.to_string();
        }
    }

    if !current.is_empty() {
        segments.push(current);
    }

    if segments.is_empty() {
        segments.push(String::new());
    }

    segments
}

/// Calculates the preferred bubble width for a chat message.
///
/// - `upper = min(480, chat_width.saturating_sub(96))`
/// - `lower = min(120, upper)`
/// - Text is wrapped to `(upper - 24)` using [`wrap_text`] rules.
/// - `natural` is the maximum `measure(line)` among wrapped lines.
/// - Result is `clamp(natural + 24, lower, upper)`.
pub fn bubble_width(text: &str, chat_width: u32, measure: impl Fn(&str) -> u32) -> u32 {
    let upper = 480u32.min(chat_width.saturating_sub(96));
    let lower = 120u32.min(upper);
    let wrap_width = upper.saturating_sub(24);
    let lines = wrap_text(text, wrap_width, &measure);
    let natural = lines.iter().map(|line| measure(line)).max().unwrap_or(0);
    (natural + 24).clamp(lower, upper)
}

/// Formats a dialog timestamp in UTC.
///
/// Rules (all UTC, no external crates):
/// - If `ts > now`, returns `"HH:MM"`.
/// - If `ts` is on the same UTC day as `now`, returns `"HH:MM"`.
/// - If the day difference is 1..=6, returns weekday `"Mon".."Sun"` of `ts`.
/// - Otherwise returns `"DD.MM.YY"`.
///
/// Negative timestamps (before 1970) are supported.
pub fn format_dialog_date(ts: i64, now: i64) -> String {
    if ts > now {
        return format_hhmm(ts);
    }

    let ts_day = days_from_unix(ts);
    let now_day = days_from_unix(now);

    if ts_day == now_day {
        return format_hhmm(ts);
    }

    let diff = now_day - ts_day;
    if (1..=6).contains(&diff) {
        return weekday_name(ts_day).to_string();
    }

    format_ddmmyy(ts_day)
}

/// Returns UTC clock formatted as `HH:MM`.
fn format_hhmm(ts: i64) -> String {
    let sec = ts.rem_euclid(86_400) as u32;
    let hour = sec / 3_600;
    let min = (sec % 3_600) / 60;
    format!("{:02}:{:02}", hour, min)
}

/// Converts Unix timestamp seconds to days since Unix epoch (1970-01-01), floor division.
fn days_from_unix(ts: i64) -> i64 {
    ts.div_euclid(86_400)
}

/// Returns weekday name for days since Unix epoch; 1970-01-01 was Thursday.
fn weekday_name(days: i64) -> &'static str {
    const NAMES: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let idx = days.rem_euclid(7) as usize;
    NAMES[idx]
}

/// Formats days since Unix epoch as `DD.MM.YY`.
fn format_ddmmyy(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    let yy = (y.rem_euclid(100)) as u32;
    format!("{:02}.{:02}.{:02}", d, m, yy)
}

/// Converts days since Unix epoch to civil date (year, month, day).
///
/// Implements Howard Hinnant's civil-from-days algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

#[cfg(test)]
mod tests {
    use super::{bubble_width, format_dialog_date, wrap_text};

    fn char_width(s: &str) -> u32 {
        s.chars().count() as u32
    }

    #[test]
    fn empty_text_wraps_to_empty_line() {
        let lines = wrap_text("", 10, char_width);
        assert_eq!(lines, vec![""]);
    }

    #[test]
    fn single_long_word_breaks_by_chars() {
        let lines = wrap_text("abcdefghij", 4, char_width);
        assert_eq!(lines, vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn url_longer_than_max_width_breaks() {
        let url = "https://example.com/very/long/path?query=value";
        let lines = wrap_text(url, 10, char_width);
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(char_width(line) <= 10);
            assert!(!line.ends_with(' '));
        }
        let joined: String = lines.concat();
        assert_eq!(joined, url);
    }

    #[test]
    fn multiple_newlines_preserve_empty_paragraphs() {
        let lines = wrap_text("a\n\nb\n\n\nc", 10, char_width);
        assert_eq!(lines, vec!["a", "", "b", "", "", "c"]);
    }

    #[test]
    fn cjk_text_wraps_by_measure() {
        // Each CJK char counts as width 2 in this measure.
        let measure = |s: &str| s.chars().count() as u32 * 2;
        let lines = wrap_text("漢字漢字漢", 6, measure);
        assert_eq!(lines, vec!["漢字漢", "字漢"]);
    }

    #[test]
    fn emoji_wraps_and_breaks_correctly() {
        let text = "😀😃😄😁🙂";
        let lines = wrap_text(text, 2, char_width);
        assert_eq!(lines, vec!["😀😃", "😄😁", "🙂"]);
    }

    #[test]
    fn exact_fit_boundary_does_not_wrap() {
        let lines = wrap_text("ab cd", 5, char_width);
        assert_eq!(lines, vec!["ab cd"]);
    }

    #[test]
    fn max_width_zero_treated_as_one() {
        let lines = wrap_text("abc", 0, char_width);
        assert_eq!(lines, vec!["a", "b", "c"]);
    }

    #[test]
    fn bubble_width_narrow_chat() {
        let w = bubble_width("hello world", 200, char_width);
        // upper=min(480,104)=104, lower=min(120,104)=104, so always 104
        assert_eq!(w, 104);
    }

    #[test]
    fn bubble_width_wide_chat() {
        let w = bubble_width("hello", 4000, char_width);
        // upper=480, lower=120, wrap_width=456, natural=5, result=clamp(29,120,480)=120
        assert_eq!(w, 120);
    }

    #[test]
    fn bubble_width_empty_text() {
        let w = bubble_width("", 400, char_width);
        // upper=min(480,304)=304, lower=120, wrap_width=280, natural=0, result=clamp(24,120,304)=120
        assert_eq!(w, 120);
    }

    #[test]
    fn date_same_day_and_minute_boundary() {
        // 2024-01-01 23:59:00 UTC and 2024-01-02 00:01:00 UTC are different days.
        let ts = 1_704_153_540; // 2024-01-01 23:59:00 UTC
        let now = 1_704_153_660; // 2024-01-02 00:01:00 UTC
        assert_eq!(format_dialog_date(ts, now), "Mon");
        assert_eq!(format_dialog_date(now, now), "00:01");
    }

    #[test]
    fn date_six_days_23_hours() {
        let now = 1_704_754_800; // 2024-01-08 23:00:00 UTC
        let ts = now - (6 * 86_400 + 23 * 3_600); // 2024-01-02 00:00:00 UTC, 6d23h earlier
        assert_eq!(now / 86_400 - ts / 86_400, 6);
        assert_eq!(format_dialog_date(ts, now), "Tue");
    }

    #[test]
    fn date_exactly_seven_days_shows_ddmmyy() {
        let now = 1_704_153_600; // 2024-01-02 00:00:00 UTC
        let ts = now - 7 * 86_400; // 2023-12-26
        assert_eq!(format_dialog_date(ts, now), "26.12.23");
    }

    #[test]
    fn date_leap_day_2024() {
        let ts = 1_709_164_800; // 2024-02-29 00:00:00 UTC
        let now = ts + 8 * 86_400;
        assert_eq!(format_dialog_date(ts, now), "29.02.24");
    }

    #[test]
    fn date_negative_timestamp_and_future() {
        // 1969-12-31 23:59:59 UTC is one day before epoch day; within 6 days of now=0.
        assert_eq!(format_dialog_date(-1, 0), "Wed");
        let now = 1_700_000_000;
        assert_eq!(format_dialog_date(now + 10, now), "22:13");
    }

    #[test]
    fn wrap_keeps_words_that_fit() {
        let lines = wrap_text("hello world", 5, char_width);
        assert_eq!(lines, vec!["hello", "world"]);
    }
}
