//! Pure helpers shared by the protocol and UI layers.
//!
//! Nothing here touches grammers or Slint: helpers take plain values and
//! return plain values, so both layers can use them without depending on each
//! other. See `PORTING.md` for the Telegram Desktop functions each one mirrors.

pub mod date_format;
pub mod text_parser;
