//! Channel-backed transport with deterministic completions and live fixtures.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::text_send::Acknowledgement;
use anyhow::Context as _;
use tokio::sync::{mpsc, oneshot};

use super::{SentText, TgClient};

/// A recorded send; a test controls when the RPC eventually completes.
#[derive(Debug)]
pub struct MockSend {
    pub text: SentText,
    pub reply: oneshot::Sender<Result<Acknowledgement, String>>,
}

/// A Telegram transport with no network or session dependency.
#[derive(Debug, Clone)]
pub struct MockTg {
    sends: mpsc::Sender<MockSend>,
    sign_outs: Arc<AtomicUsize>,
}

impl MockTg {
    /// Return the transport and its observed sends.
    #[must_use]
    pub fn new() -> (Self, mpsc::Receiver<MockSend>) {
        let (sends, requests) = mpsc::channel(16);
        (
            Self {
                sends,
                sign_outs: Arc::default(),
            },
            requests,
        )
    }

    /// Report the number of invalidation requests made by the test workflow.
    #[must_use]
    pub fn sign_out_count(&self) -> usize {
        self.sign_outs.load(Ordering::Relaxed)
    }
}

impl TgClient for MockTg {
    async fn sign_out(&self) -> anyhow::Result<()> {
        self.sign_outs.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    async fn send(&self, text: SentText) -> anyhow::Result<Acknowledgement> {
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
    use crate::tg::transport::SentText;
    use grammers_client::session::types::{PeerAuth, PeerId, PeerRef};

    #[tokio::test]
    async fn closing_the_fixture_is_a_send_error() {
        let (transport, requests) = MockTg::new();
        drop(requests);
        let result = transport
            .send(SentText {
                peer: PeerRef {
                    id: PeerId::user(1).unwrap(),
                    auth: PeerAuth::default(),
                },
                random_id: 42,
                text: "test".into(),
                reply_to: None,
            })
            .await;
        assert!(result.is_err());
    }
}
