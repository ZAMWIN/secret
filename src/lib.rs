//! Shared Telegram adapter and feature-gated application core.

#[path = "tg/text_send.rs"]
pub mod text_send;

#[cfg(feature = "v2")]
#[path = "app/v2/mod.rs"]
pub mod app;
#[cfg(feature = "v2")]
#[path = "tg/transport/mod.rs"]
pub mod transport;
