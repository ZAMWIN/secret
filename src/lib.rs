//! Feature-gated application core for the new Telegram client.

#[cfg(feature = "v2")]
#[path = "app/v2/mod.rs"]
pub mod app;
#[cfg(feature = "v2")]
#[path = "tg/transport/mod.rs"]
pub mod transport;
