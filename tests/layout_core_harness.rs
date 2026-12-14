//! Single hidden layout harness. Every case is shared by both bake-off
//! solutions and the extracted `layout-core` crate, so a regression in either
//! wrapping, bubble sizing or date formatting fails one deterministic gate.

use layout_core::{bubble_width, format_dialog_date, wrap_text, wrap_text_with_stats};

fn chars(s: &str) -> u32 {
    u32::try_from(s.chars().count()).unwrap_or(u32::MAX)
}

fn double_chars(s: &str) -> u32 {
    u32::try_from(s.chars().count()).unwrap_or(u32::MAX) * 2
}

#[test]
fn wrap_empty_paragraphs_and_whitespace() {
    assert_eq!(wrap_text("", 10, chars), vec![""]);
    assert_eq!(wrap_text("a\n\nb", 10, chars), vec!["a", "", "b"]);
    assert_eq!(wrap_text("a  b", 10, chars), vec!["a b"]);
}

#[test]
fn wrap_exact_fit_and_one_over() {
    assert_eq!(wrap_text("ab cd", 5, chars), vec!["ab cd"]);
    assert_eq!(wrap_text("ab cd", 4, chars), vec!["ab", "cd"]);
}

#[test]
fn wrap_long_word_and_zero_width() {
    assert_eq!(
        wrap_text("abcdefghij", 4, chars),
        vec!["abcd", "efgh", "ij"]
    );
    assert_eq!(wrap_text("abc", 0, chars), vec!["a", "b", "c"]);
}

#[test]
fn wrap_cjk_by_measure() {
    assert_eq!(
        wrap_text("漢字漢字漢", 6, double_chars),
        vec!["漢字漢", "字漢"]
    );
}

#[test]
fn wrap_never_leaves_trailing_spaces() {
    let lines = wrap_text("one two three four five", 9, chars);
    assert!(lines.iter().all(|line| !line.ends_with(' ')));
    assert_eq!(lines.concat().replace(' ', ""), "onetwothreefourfive");
}

#[test]
fn long_word_flow_sticks_following_words() {
    let lines = wrap_text("abcdefghij x", 4, chars);
    assert_eq!(&lines[..2], &["abcd", "efgh"]);
    assert_eq!(lines[2..].concat().replace(' ', ""), "ijx");
}

#[test]
fn bubble_width_bounds() {
    assert_eq!(
        bubble_width("hello", 200, |s| u32::try_from(s.chars().count())
            .unwrap_or(u32::MAX)
            * 10),
        104
    );
    assert_eq!(bubble_width("hello", 4000, chars), 160);
    assert_eq!(bubble_width("", 4000, chars), 160);
    assert_eq!(
        bubble_width(&"x".repeat(100), 4000, |s| u32::try_from(s.chars().count())
            .unwrap_or(u32::MAX)
            * 10),
        422
    );
}

#[test]
fn dialog_dates() {
    let midnight = 1_704_153_540;
    let after = 1_704_153_660;
    assert_eq!(format_dialog_date(midnight, after), "23:59");
    assert_eq!(format_dialog_date(after, after), "00:01");
    let ts = 1_704_067_200;
    assert_eq!(format_dialog_date(ts, ts + 6 * 86_400 + 23 * 3600), "Mon");
    assert_eq!(format_dialog_date(ts, ts + 7 * 86_400), "01.01.24");
    assert_eq!(format_dialog_date(1_709_208_000, 1_709_208_000), "12:00");
    assert_eq!(format_dialog_date(-1, 0), "23:59");
    assert_eq!(
        format_dialog_date(1_700_000_000 + 10, 1_700_000_000),
        "22:13"
    );
    assert_eq!(format_dialog_date(-8 * 86_400, 0), "24.12.69");
}

#[test]
fn extreme_measure_saturates() {
    let huge = |_s: &str| u32::MAX - 10;
    let _ = bubble_width("abcdefghij", 4, huge);
    let lines = wrap_text("abc", 2, huge);
    assert_ne!(lines, [] as [std::string::String; 0]);
}

#[test]
fn repeated_words_are_measured_once() {
    let (lines, stats) = wrap_text_with_stats("go go go", 80, chars);
    assert_eq!(lines, vec!["go go go"]);
    assert_eq!(stats.word_measure_calls, 1);
    assert_eq!(stats.total(), 3);
}
