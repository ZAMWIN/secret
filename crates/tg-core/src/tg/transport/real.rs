//! grammers transport for an already authorized, persisted session.

use crate::text_send::{self, Acknowledgement};
use anyhow::{Context as _, Result};
use grammers_client::Client;
use tokio::sync::mpsc;

use super::{SentText, TgClient};
use crate::tg::updates::{self, LiveEvent, UpdatesLike};

/// An authorized client. Each send receives the peer capability selected by the worker.
pub struct RealTg {
    client: Client,
}

impl RealTg {
    #[must_use]
    pub const fn new(client: Client) -> Self {
        Self { client }
    }

    ///
    /// # Errors
    /// Fails when the update stream cannot be started or forwarded.
    pub async fn stream(
        self,
        raw: mpsc::Receiver<UpdatesLike>,
        events: mpsc::Sender<LiveEvent>,
    ) -> Result<()> {
        Box::pin(updates::stream_once(self.client, raw, &events)).await
    }
}

impl TgClient for RealTg {
    async fn send(&self, text: SentText) -> Result<Acknowledgement> {
        text_send::send(
            &self.client,
            text.peer,
            text.text,
            text.random_id,
            text.reply_to,
        )
        .await
    }

    async fn sign_out(&self) -> Result<()> {
        self.client
            .sign_out()
            .await
            .context("sign out of Telegram")?;
        Ok(())
    }
}
