//! Pure, dependency-free layout primitives shared by the Iced UI and the app
//! core. The wrapping and bubble helpers are a cleaned-up port of the
//! `docs/history/bakeoff/hy4flash.rs` winner, with the long-word flow semantics from
//! `docs/history/bakeoff/iceman.rs`. Date labels are a port of Telegram Desktop's
//! `Ui::FormatDialogsDate` (see `PORTING.md`).
//!
//! Every function is deterministic, side-effect free and safe on extreme
//! inputs (saturating arithmetic only).

pub mod bubble;
pub mod date;
pub mod wrap;

pub use bubble::{bubble_geometry, bubble_width, BubbleGeometry, FOOTER_GAP};
pub use date::{
    format_day_separator, format_day_separator_at, format_dialog_date, format_dialog_date_at,
    DateFormatter,
};
pub use wrap::{text_width, truncate_with_ellipsis, wrap_text, wrap_text_with_stats, WrapStats};

/// Fixed height of a dialog row in the sidebar, in logical pixels.
pub const DIALOG_ROW_HEIGHT: u32 = 62;

#[cfg(test)]
mod tests {
    use super::{bubble_width, format_dialog_date, wrap_text};

    fn px(s: &str) -> u32 {
        u32::try_from(s.chars().count()).unwrap_or(u32::MAX) * 10
    }

    #[test]
    fn public_reexports_are_usable() {
        assert_eq!(wrap_text("", 80, px), vec![""]);
        assert_eq!(bubble_width("hello", 200, px), 104);
        assert_eq!(format_dialog_date(-1, 0), "23:59");
    }
}
