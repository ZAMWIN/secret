//! Greedy text wrapping with cached measurements and safe long-word breaking.
//!
//! Ported from `docs/history/bakeoff/hy4flash.rs` (bake-off winner). The last segment of a
//! broken long word starts the current line and following words stick to it,
//! as in `docs/history/bakeoff/iceman.rs`. All widths are in abstract "measure pixels".

use std::collections::HashMap;

/// Counters that make the measurement cache observable in tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WrapStats {
    /// Calls made for a word width (each distinct word is measured once).
    pub word_measure_calls: u32,
    /// Calls made while accumulating a candidate line.
    pub line_measure_calls: u32,
    /// Calls made while breaking an over-wide word.
    pub split_measure_calls: u32,
}

impl WrapStats {
    /// Total number of `measure` invocations.
    #[must_use]
    pub const fn total(self) -> u32 {
        self.word_measure_calls
            .saturating_add(self.line_measure_calls)
            .saturating_add(self.split_measure_calls)
    }
}

/// Wrap `text` so every returned line fits `max_width`.
///
/// Paragraphs split on `'\n'`; empty paragraphs remain empty lines. Words are
/// joined by a single space and no trailing spaces are produced. `max_width`
/// of zero is treated as one.
pub fn wrap_text(text: &str, max_width: u32, measure: impl Fn(&str) -> u32) -> Vec<String> {
    let mut stats = WrapStats::default();
    wrap_inner(text, max_width, &measure, &mut stats)
}

/// Wrap `text` and return the measurement counters alongside the lines.
pub fn wrap_text_with_stats(
    text: &str,
    max_width: u32,
    measure: impl Fn(&str) -> u32,
) -> (Vec<String>, WrapStats) {
    let mut stats = WrapStats::default();
    let lines = wrap_inner(text, max_width, &measure, &mut stats);
    (lines, stats)
}

/// Approximate rendered width of `text` at `font_size` logical pixels.
///
/// A renderer-free estimate for view construction: combining marks and
/// zero-width joiners take no space, East-Asian and emoji code points take a
/// full em, and everything else takes roughly half. It is the single width
/// heuristic shared by the sidebar and the message feed; pixel-exact layout
/// still requires the real renderer font metrics.
#[must_use]
pub fn text_width(text: &str, font_size: u16) -> u32 {
    text.chars().fold(0u32, |width, ch| {
        let codepoint = ch as u32;
        let advance = if matches!(
            codepoint,
            0x0300..=0x036f
                | 0x1ab0..=0x1aff
                | 0x1dc0..=0x1dff
                | 0x20d0..=0x20ff
                | 0xfe00..=0xfe0f
                | 0xfe20..=0xfe2f
                | 0x1f3fb..=0x1f3ff
                | 0xe0100..=0xe01ef
                | 0x200d
        ) {
            0
        } else if matches!(
            codepoint,
            0x1100..=0x11ff
                | 0x2e80..=0xa4cf
                | 0xac00..=0xd7af
                | 0xf900..=0xfaff
                | 0xfe10..=0xfe6f
                | 0xff01..=0xff60
                | 0xffe0..=0xffe6
                | 0x1f300..=0x1faff
                | 0x20000..=0x3fffd
        ) {
            u32::from(font_size)
        } else {
            u32::from(font_size.saturating_add(1)) / 2
        };
        width.saturating_add(advance)
    })
}

/// Replace overflowing text with a single-line ellipsis using the supplied width measure.
///
/// Newline characters become spaces. Truncation keeps common combining,
/// variation-selector, skin-tone, flag, and zero-width-joiner sequences intact.
pub fn truncate_with_ellipsis(text: &str, max_width: u32, measure: impl Fn(&str) -> u32) -> String {
    let single_line: String = text
        .chars()
        .map(|ch| if matches!(ch, '\n' | '\r') { ' ' } else { ch })
        .collect();
    if measure(&single_line) <= max_width {
        return single_line;
    }

    let ellipsis = "…";
    let ellipsis_width = measure(ellipsis);
    if ellipsis_width > max_width {
        return String::new();
    }

    let mut end = 0;
    for cluster_end in grapheme_ends(&single_line) {
        let candidate_width = measure(&single_line[..cluster_end]).saturating_add(ellipsis_width);
        if candidate_width > max_width {
            break;
        }
        end = cluster_end;
    }

    let mut output = single_line[..end].to_owned();
    output.push_str(ellipsis);
    output
}

fn grapheme_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut previous = None;
    let mut regional_indicators = 0u32;

    for (index, ch) in text.char_indices() {
        let joins_previous = index == 0
            || is_grapheme_extension(ch)
            || ch == '\u{200d}'
            || previous == Some('\u{200d}')
            || (is_regional_indicator(ch)
                && previous.is_some_and(is_regional_indicator)
                && regional_indicators % 2 == 1);
        if !joins_previous {
            ends.push(index);
        }

        if is_regional_indicator(ch) {
            regional_indicators = if previous.is_some_and(is_regional_indicator) {
                regional_indicators.saturating_add(1)
            } else {
                1
            };
        } else {
            regional_indicators = 0;
        }
        previous = Some(ch);
    }
    if !text.is_empty() {
        ends.push(text.len());
    }
    ends
}

const fn is_grapheme_extension(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036f
            | 0x1ab0..=0x1aff
            | 0x1dc0..=0x1dff
            | 0x20d0..=0x20ff
            | 0xfe00..=0xfe0f
            | 0xfe20..=0xfe2f
            | 0x1f3fb..=0x1f3ff
            | 0xe0100..=0xe01ef
    )
}

const fn is_regional_indicator(ch: char) -> bool {
    matches!(ch as u32, 0x1f1e6..=0x1f1ff)
}

fn wrap_inner(
    text: &str,
    max_width: u32,
    measure: &impl Fn(&str) -> u32,
    stats: &mut WrapStats,
) -> Vec<String> {
    let max_width = max_width.max(1);
    let mut lines = Vec::new();

    for paragraph in text.split('\n') {
        let words: Vec<&str> = paragraph.split_whitespace().collect();
        if words.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cache: HashMap<&str, u32> = HashMap::new();
        let mut current = String::new();

        for word in words {
            let word_width = *cache.entry(word).or_insert_with(|| {
                stats.word_measure_calls = stats.word_measure_calls.saturating_add(1);
                measure(word)
            });

            if word_width > max_width {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                let segments = split_long_word(word, max_width, measure, stats);
                let mut last = None;
                for segment in segments {
                    if let Some(previous) = last {
                        lines.push(previous);
                    }
                    last = Some(segment);
                }
                if let Some(segment) = last {
                    current = segment;
                }
                continue;
            }
            if current.is_empty() {
                current.push_str(word);
                continue;
            }
            let mut candidate =
                String::with_capacity(current.len().saturating_add(1).saturating_add(word.len()));
            candidate.push_str(&current);
            candidate.push(' ');
            candidate.push_str(word);
            stats.line_measure_calls = stats.line_measure_calls.saturating_add(1);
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

/// Break one over-wide word at `char` boundaries; a single char wider than
/// `max_width` is emitted whole so progress is always guaranteed.
fn split_long_word(
    word: &str,
    max_width: u32,
    measure: &impl Fn(&str) -> u32,
    stats: &mut WrapStats,
) -> Vec<String> {
    let mut segments = Vec::new();
    let mut segment = String::new();

    for ch in word.chars() {
        let mut candidate = segment.clone();
        candidate.push(ch);
        stats.split_measure_calls = stats.split_measure_calls.saturating_add(1);
        if segment.is_empty() || measure(&candidate) <= max_width {
            segment = candidate;
            continue;
        }
        segments.push(std::mem::take(&mut segment));
        segment = ch.to_string();
    }
    if !segment.is_empty() {
        segments.push(segment);
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> u32 {
        u32::try_from(s.chars().count()).unwrap_or(u32::MAX)
    }

    #[test]
    fn empty_and_newline_paragraphs() {
        assert_eq!(wrap_text("", 10, chars), vec![""]);
        assert_eq!(wrap_text("a\n\nb", 10, chars), vec!["a", "", "b"]);
    }

    #[test]
    fn long_word_flow_sticks_following_words() {
        assert_eq!(
            wrap_text("abcdefghij x", 4, chars),
            vec!["abcd", "efgh", "ij x"]
        );
    }

    #[test]
    fn repeated_words_are_measured_once() {
        let (_, stats) = wrap_text_with_stats("one one one", 80, chars);
        assert_eq!(stats.word_measure_calls, 1);
        assert_eq!(stats.total(), 3);
    }

    #[test]
    fn no_trailing_spaces() {
        let lines = wrap_text("one two three", 70, |s| {
            u32::try_from(s.chars().count()).unwrap_or(u32::MAX) * 10
        });
        assert!(lines.iter().all(|line| !line.ends_with(' ')));
    }

    #[test]
    fn ellipsis_respects_measured_width_for_long_latin_cjk_and_rtl_text() {
        let measure = |text: &str| {
            text.chars()
                .map(|ch| {
                    if matches!(ch as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af) {
                        14
                    } else {
                        7
                    }
                })
                .sum()
        };
        let latin = truncate_with_ellipsis(&"x".repeat(40), 70, measure);
        let cjk = truncate_with_ellipsis("漢字かなカナ漢字", 60, measure);
        let rtl = truncate_with_ellipsis("العربيةالعربية", 56, measure);

        assert!(latin.ends_with('…'));
        assert!(cjk.ends_with('…'));
        assert!(rtl.ends_with('…'));
        assert!(measure(&latin) <= 70);
        assert!(measure(&cjk) <= 60);
        assert!(measure(&rtl) <= 56);
        assert!(latin.len() < 40);
    }

    #[test]
    fn ellipsis_keeps_zwj_families_and_replaces_newlines() {
        let family = "👨‍👩‍👧‍👦";
        let input = format!("{family}{family}");
        let measure = |text: &str| {
            text.chars()
                .map(|ch| if ch == '\u{200d}' { 0 } else { 14 })
                .sum()
        };
        let output = truncate_with_ellipsis(&input, 80, measure);

        assert_eq!(output, format!("{family}…"));
        assert_eq!(
            truncate_with_ellipsis("first\nsecond", 100, |text| u32::try_from(text.len())
                .unwrap()),
            "first second"
        );
    }

    #[test]
    fn text_width_is_em_aware_and_ignores_joins() {
        assert_eq!(text_width("ab", 14), 14);
        assert_eq!(text_width("漢字", 14), 28);
        assert_eq!(text_width("🙂", 14), 14);
        // A combining mark and a zero-width joiner add no width.
        assert_eq!(text_width("e\u{0301}", 14), text_width("e", 14));
        assert_eq!(text_width("👨\u{200d}👩", 14), 28);
        assert_eq!(text_width("", 14), 0);
    }
}
