//! Channel-backed transport with deterministic completions and live fixtures.

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Context as _;
use tokio::sync::{mpsc, oneshot};

use super::{SentText, TgClient, TgEvent};

/// A recorded send; a test controls when the RPC eventually completes.
#[derive(Debug)]
pub struct MockSend {
    pub text: SentText,
    pub reply: oneshot::Sender<Result<i32, String>>,
}

/// A Telegram transport with no network or session dependency.
#[derive(Debug)]
pub struct MockTg {
    sends: mpsc::Sender<MockSend>,
    events: Option<mpsc::Receiver<TgEvent>>,
    sign_outs: AtomicUsize,
}

impl MockTg {
    /// Return the transport, its observed sends, and a fixture event sender.
    pub fn new() -> (Self, mpsc::Receiver<MockSend>, mpsc::Sender<TgEvent>) {
        let (sends, requests) = mpsc::channel(16);
        let (updates, events) = mpsc::channel(16);
        (
            Self {
                sends,
                events: Some(events),
                sign_outs: AtomicUsize::new(0),
            },
            requests,
            updates,
        )
    }

    /// Report the number of invalidation requests made by the test workflow.
    pub fn sign_out_count(&self) -> usize {
        self.sign_outs.load(Ordering::Relaxed)
    }
}

impl TgClient for MockTg {
    async fn sign_out(&self) -> anyhow::Result<()> {
        self.sign_outs.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn take_events(&mut self) -> Option<mpsc::Receiver<TgEvent>> {
        self.events.take()
    }

    async fn send(&self, text: SentText) -> anyhow::Result<i32> {
        let (reply, result) = oneshot::channel();
        self.sends
            .send(MockSend { text, reply })
            .await
            .context("mock sends closed")?;
        result
            .await
            .context("mock reply closed")?
            .map_err(anyhow::Error::msg)
    }
}

#[cfg(test)]
mod tests {
    use super::{MockTg, TgClient as _};
    use crate::transport::{ChatId, SentText};

    #[tokio::test]
    async fn closing_the_fixture_is_a_send_error() {
        let (transport, requests, _) = MockTg::new();
        drop(requests);
        let result = transport
            .send(SentText {
                chat: ChatId(1),
                random_id: 42,
                text: "test".into(),
            })
            .await;
        assert!(result.is_err());
    }
}
