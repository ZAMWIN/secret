//! Bubble width computation derived from the bake-off winner.
//!
//! Matches Telegram Desktop's message geometry: the cap is
//! `min(430, chat_width - 96)` (`msgMaxWidth`), the floor is `min(160, cap)`
//! (`msgMinWidth`), and the text is wrapped at `cap - 22` (11 px padding on
//! each side). The widest line plus 22 px is clamped into `[floor, cap]`.
//! Saturating arithmetic keeps pathological `measure` implementations from
//! panicking.

use crate::wrap::wrap_text;

/// Compute a clamped bubble width in abstract pixels.
pub fn bubble_width(text: &str, chat_width: u32, measure: impl Fn(&str) -> u32) -> u32 {
    let upper = 430u32.min(chat_width.saturating_sub(96));
    let lower = 160u32.min(upper);
    let content_width = upper.saturating_sub(22);
    let lines = wrap_text(text, content_width, &measure);
    let natural = lines.iter().map(|line| measure(line)).max().unwrap_or(0);
    natural.saturating_add(22).clamp(lower, upper)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(s: &str) -> u32 {
        s.chars().count() as u32 * 10
    }

    #[test]
    fn bounds_and_growth() {
        assert_eq!(bubble_width("hello", 200, px), 104);
        assert_eq!(bubble_width("hello", 4000, px), 160);
        assert_eq!(bubble_width("", 4000, px), 160);
        assert_eq!(bubble_width(&"x".repeat(100), 4000, px), 422);
    }

    #[test]
    fn extreme_measure_does_not_panic() {
        let huge = |_s: &str| u32::MAX - 10;
        assert_eq!(bubble_width("abc", 4000, huge), 430);
    }
}
