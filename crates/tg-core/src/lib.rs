//! Protocol adapter for tg-rs.
//!
//! Everything that touches grammers, the SQLite session, the live update
//! stream or the SOCKS5→obfuscated2 proxy bridge lives here. No UI type is
//! defined in this crate. Tantivy and the legacy local index are deliberately
//! not carried into the Iced phase (ADR 0008).

#[path = "tg/text_send.rs"]
pub mod text_send;

pub mod perf;
pub mod proxy_bridge;
pub mod tg;
pub mod utils;
