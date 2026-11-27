//! Protocol boundary for the application worker and its offline fixtures.

use std::future::Future;

use tokio::sync::mpsc;

mod mock;
mod real;

pub use mock::{MockSend, MockTg};
pub use real::RealTg;

/// A stable Telegram conversation identity, independent of sidebar ordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChatId(pub i64);

/// An outgoing text and its Telegram idempotency key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentText {
    pub chat: ChatId,
    pub random_id: i64,
    pub text: String,
}

/// Update payloads the worker can apply without holding a protocol object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TgEvent {
    NewText {
        chat: ChatId,
        id: i32,
        text: String,
        outgoing: bool,
    },
    MessageId {
        nonce: i64,
        id: i32,
    },
    Offline,
}

/// Authenticating the transport happens before it is handed to the worker.
pub trait TgClient: Send + Sync + 'static {
    fn take_events(&mut self) -> Option<mpsc::Receiver<TgEvent>>;

    fn send(&self, text: SentText) -> impl Future<Output = anyhow::Result<i32>> + Send;

    /// Invalidate the current authorization with Telegram.
    fn sign_out(&self) -> impl Future<Output = anyhow::Result<()>> + Send;
}

#[cfg(test)]
mod tests {
    use super::{MockTg, TgClient as _};

    #[test]
    fn an_update_receiver_has_only_one_owner() {
        let (mut transport, _, _) = MockTg::new();
        assert!(transport.take_events().is_some());
        assert!(transport.take_events().is_none());
    }
}
