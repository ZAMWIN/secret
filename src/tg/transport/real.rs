//! grammers transport for an already authorized, persisted session.

use std::collections::HashMap;

use anyhow::{Context as _, Result};
use grammers_client::sender::UpdatesConfiguration;
use grammers_client::session::{
    types::{PeerId, PeerRef},
    updates::UpdatesLike,
};
use grammers_client::update::Update;
use grammers_client::{tl, Client};
use tokio::sync::mpsc;

use super::{ChatId, SentText, TgClient, TgEvent};

/// An authorized client with the peer capabilities obtained during initial load.
pub struct RealTg {
    client: Client,
    peers: HashMap<ChatId, PeerRef>,
    raw: Option<mpsc::Receiver<UpdatesLike>>,
}

impl RealTg {
    /// Create an adapter for account operations that do not need the update receiver.
    pub fn account(client: Client) -> Self {
        Self {
            client,
            peers: HashMap::new(),
            raw: None,
        }
    }

    /// Supply the update receiver once, after persisting the session and peers.
    pub fn new(
        client: Client,
        peers: impl IntoIterator<Item = PeerRef>,
        raw: mpsc::Receiver<UpdatesLike>,
    ) -> Self {
        let peers = peers
            .into_iter()
            .map(|peer| (chat_id(peer.id), peer))
            .collect();
        Self {
            client,
            peers,
            raw: Some(raw),
        }
    }
}

impl TgClient for RealTg {
    fn take_events(&mut self) -> Option<mpsc::Receiver<TgEvent>> {
        let raw = self.raw.take()?;
        let client = self.client.clone();
        let (events, rx) = mpsc::channel(64);
        tokio::spawn(stream(client, raw, events));
        Some(rx)
    }

    async fn send(&self, text: SentText) -> Result<i32> {
        let peer = self.peers.get(&text.chat).context("unknown conversation")?;
        Ok(
            crate::text_send::send(&self.client, *peer, text.text, text.random_id, None)
                .await?
                .id,
        )
    }

    async fn sign_out(&self) -> Result<()> {
        self.client
            .sign_out()
            .await
            .context("sign out of Telegram")?;
        Ok(())
    }
}

fn chat_id(peer: PeerId) -> ChatId {
    ChatId(peer.bot_api_dialog_id().unwrap_or(0))
}

async fn stream(client: Client, raw: mpsc::Receiver<UpdatesLike>, events: mpsc::Sender<TgEvent>) {
    let Ok(mut stream) = client
        .stream_updates(raw, UpdatesConfiguration { catch_up: true })
        .await
    else {
        return;
    };
    loop {
        let update = tokio::select! {
            () = events.closed() => break,
            result = stream.next() => match result {
                Ok(update) => update,
                Err(err) => {
                    tracing::debug!(error = %err, "v2 update stream ended");
                    break;
                }
            },
        };
        let event = match update {
            Update::NewMessage(message) | Update::MessageEdited(message) => TgEvent::NewText {
                chat: chat_id(message.peer_id()),
                id: message.id(),
                text: message.text().into(),
                outgoing: message.outgoing(),
            },
            other => match other.raw() {
                tl::enums::Update::MessageId(id) => TgEvent::MessageId {
                    nonce: id.random_id,
                    id: id.id,
                },
                _ => continue,
            },
        };
        if events.send(event).await.is_err() {
            break;
        }
    }
}
