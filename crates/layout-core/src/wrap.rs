//! Greedy text wrapping with cached measurements and safe long-word breaking.
//!
//! Ported from `bakeoff/hy4flash.rs` (bake-off winner). The last segment of a
//! broken long word starts the current line and following words stick to it,
//! as in `bakeoff/iceman.rs`. All widths are in abstract "measure pixels".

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
    pub fn total(self) -> u32 {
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
        s.chars().count() as u32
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
        let lines = wrap_text("one two three", 70, |s| s.chars().count() as u32 * 10);
        assert!(lines.iter().all(|line| !line.ends_with(' ')));
    }
}
