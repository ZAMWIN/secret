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

/// Horizontal gap between the last text line and an inline footer.
pub const FOOTER_GAP: u32 = 8;

/// Bubble width plus whether the footer (clock, ticks, views) fits on the
/// last text line, widening the bubble up to the cap when that is enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BubbleGeometry {
    pub width: u32,
    pub footer_inline: bool,
    pub last_line_width: u32,
}

/// Like [`bubble_width`], but also decides the footer placement for a
/// footer already measured to `footer_width` abstract pixels.
pub fn bubble_geometry(
    text: &str,
    chat_width: u32,
    footer_width: u32,
    measure: impl Fn(&str) -> u32,
) -> BubbleGeometry {
    let upper = 430u32.min(chat_width.saturating_sub(96));
    let lower = 160u32.min(upper);
    let content_width = upper.saturating_sub(22);
    let lines = wrap_text(text, content_width, &measure);
    let natural = lines.iter().map(|line| measure(line)).max().unwrap_or(0);
    let last_line_width = lines.last().map_or(0, |line| measure(line));
    let mut width = natural.saturating_add(22).clamp(lower, upper);
    let mut footer_inline = false;
    if !text.is_empty() {
        // The footer shares the last line when the widened bubble (at most
        // the cap) can hold last line + gap + footer within its content.
        let needed = last_line_width
            .saturating_add(FOOTER_GAP)
            .saturating_add(footer_width)
            .saturating_add(22);
        if needed <= upper {
            footer_inline = true;
            width = width.max(needed);
        }
    }
    BubbleGeometry {
        width,
        footer_inline,
        last_line_width,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(s: &str) -> u32 {
        u32::try_from(s.chars().count()).unwrap_or(u32::MAX) * 10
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

    #[test]
    fn short_text_puts_the_footer_on_the_last_line() {
        // "hi" is 20px at 10px/char; the bubble floor already leaves room.
        let geometry = bubble_geometry("hi", 4000, 50, px);
        assert!(geometry.footer_inline);
        assert_eq!(geometry.last_line_width, 20);
        assert!(geometry.width >= 160);
    }

    #[test]
    fn a_full_last_line_keeps_the_footer_on_its_own_line() {
        // 40 chars = 400px, content cap is 408px: nothing is left for the
        // footer next to the last line, and widening would pass the cap.
        let geometry = bubble_geometry(&"x".repeat(40), 4000, 50, px);
        assert!(!geometry.footer_inline);
        assert_eq!(geometry.width, 422);
    }

    #[test]
    fn the_bubble_widens_to_fit_the_footer_up_to_the_cap() {
        // Last line 300px + gap 8 + footer 100px = 408px content, exactly
        // the cap content width, so the bubble grows to the cap instead of
        // dropping the footer (300 + 22 padding is only 322).
        let geometry = bubble_geometry(&"x".repeat(30), 4000, 100, px);
        assert!(geometry.footer_inline);
        assert_eq!(geometry.width, 430);
    }

    #[test]
    fn an_oversized_footer_stays_below_even_for_short_text() {
        let geometry = bubble_geometry("hi", 4000, 500, px);
        assert!(!geometry.footer_inline);
    }

    #[test]
    fn empty_text_never_inlines_the_footer() {
        let geometry = bubble_geometry("", 4000, 10, px);
        assert!(!geometry.footer_inline);
        assert_eq!(geometry.width, 160);
    }

    #[test]
    fn a_short_last_line_after_wrapped_lines_inlines() {
        let geometry = bubble_geometry("aaaaaaaaaa\nbb", 4000, 40, px);
        assert!(geometry.footer_inline);
        assert_eq!(geometry.last_line_width, 20);
    }
}
