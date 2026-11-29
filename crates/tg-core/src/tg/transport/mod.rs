//! Protocol boundary for the application worker and its offline fixtures.

use std::future::Future;

use crate::text_send::Acknowledgement;
use grammers_client::session::types::PeerRef;

#[cfg(test)]
mod mock;
mod real;

#[cfg(test)]
pub use mock::MockTg;
pub use real::RealTg;

/// An outgoing text and its Telegram idempotency key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentText {
    pub peer: PeerRef,
    pub random_id: i64,
    pub text: String,
    pub reply_to: Option<i32>,
}

/// Authenticating the transport happens before it is handed to the worker.
pub trait TgClient: Send + Sync + 'static {
    fn send(&self, text: SentText) -> impl Future<Output = anyhow::Result<Acknowledgement>> + Send;

    /// Invalidate the current authorization with Telegram.
    fn sign_out(&self) -> impl Future<Output = anyhow::Result<()>> + Send;
}
