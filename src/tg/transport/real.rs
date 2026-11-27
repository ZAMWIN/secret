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
        // grammers generates its own nonce in send_message; retries must reuse ours.
        let rpc = tl::functions::messages::SendMessage {
            no_webpage: false,
            silent: false,
            background: false,
            clear_draft: false,
            noforwards: false,
            update_stickersets_order: false,
            invert_media: false,
            allow_paid_floodskip: false,
            peer: (*peer).into(),
            reply_to: None,
            message: text.text,
            random_id: text.random_id,
            reply_markup: None,
            entities: None,
            schedule_date: None,
            schedule_repeat_period: None,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            allow_paid_stars: None,
            suggested_post: None,
            rich_message: None,
        };
        let updates = self.client.invoke(&rpc).await.context("send text")?;
        accepted_id(updates, text.random_id)
            .context("send acknowledgement did not contain a message ID")
    }
}

fn chat_id(peer: PeerId) -> ChatId {
    ChatId(peer.bot_api_dialog_id().unwrap_or(0))
}

fn accepted_id(updates: tl::enums::Updates, nonce: i64) -> Option<i32> {
    let updates = match updates {
        tl::enums::Updates::UpdateShortSentMessage(sent) => return Some(sent.id),
        tl::enums::Updates::UpdateShort(short) => vec![short.update],
        tl::enums::Updates::Updates(batch) => batch.updates,
        tl::enums::Updates::Combined(batch) => batch.updates,
        _ => return None,
    };
    updates.into_iter().find_map(|update| match update {
        tl::enums::Update::MessageId(id) if id.random_id == nonce => Some(id.id),
        _ => None,
    })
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

#[cfg(test)]
mod tests {
    use super::{accepted_id, tl};

    #[test]
    fn batch_ack_is_scoped_to_the_exact_nonce() {
        let batch = || {
            tl::types::Updates {
                updates: vec![tl::types::UpdateMessageId {
                    id: 500,
                    random_id: 75,
                }
                .into()],
                users: vec![],
                chats: vec![],
                date: 0,
                seq: 0,
            }
            .into()
        };
        assert_eq!(accepted_id(batch(), 75), Some(500));
        assert_eq!(accepted_id(batch(), 76), None);
    }
}
