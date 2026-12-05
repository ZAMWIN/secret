//! Live Telegram updates.
//!
//! `grammers` owns pts/qts/seq and calls `updates.getDifference` itself on
//! gaps. This module only drives `Client::stream_updates` and translates the
//! resulting updates into plain events for the application layer.

use std::time::Duration;

use anyhow::{Context as _, Result};
use grammers_client::sender::UpdatesConfiguration;
use grammers_client::session::types::{PeerId, PeerKind, PeerRef};
pub use grammers_client::session::updates::UpdatesLike;
use grammers_client::update::Update;
use grammers_client::{tl, Client};
use tokio::sync::mpsc;

use super::client::message_info;
use super::downloader::DownloadableMessage;
use super::MessageInfo;

/// Wait this long before retrying a failed update stream.
pub const RECONNECT_DELAY: Duration = Duration::from_secs(5);

/// Something that happened on Telegram while the app was running.
#[derive(Debug)]
pub enum LiveEvent {
    /// A message arrived in any conversation.
    NewMessage {
        /// Peer the message belongs to.
        peer: PeerId,
        /// Plain message snapshot for the UI.
        message: MessageInfo,
        /// Sender reference used to request the avatar when visible.
        sender_peer: Option<(PeerId, PeerRef)>,
        /// Opaque grammers message kept for a background media download.
        download: Option<Box<DownloadableMessage>>,
    },
    MessageEdited {
        peer: PeerId,
        message: MessageInfo,
    },
    MessagesDeleted {
        scope: DeleteScope,
        ids: Vec<i32>,
    },
    /// Telegram associated a local random ID with a server message ID.
    MessageId {
        nonce: i64,
        id: i32,
    },
    OutboxRead {
        peer: PeerId,
        max_id: i32,
    },
    /// Reactions changed on one message.
    Reactions {
        peer: PeerId,
        message_id: i32,
        reactions: Vec<super::client::ReactionInfo>,
    },
    /// Typing state for a chat, with expiry determined by the app worker.
    Typing {
        peer: PeerId,
        active: bool,
    },
    Presence {
        peer: PeerId,
        status: super::profile::Presence,
    },
}

/// Channel message IDs are peer-scoped; other IDs are account-scoped.
#[derive(Clone, Copy, Debug)]
pub enum DeleteScope {
    NonChannel,
    Channel(PeerId),
}

impl DeleteScope {
    pub fn matches(self, peer: PeerId) -> bool {
        match self {
            Self::NonChannel => peer.kind() != PeerKind::Channel,
            Self::Channel(channel) => peer == channel,
        }
    }
}

/// Translate one grammers update into an application event.
///
/// Read receipts for freshly arriving outgoing messages are not known yet, so
/// their marker starts at zero (single check, not the double "read" check).
pub async fn classify(update: Update) -> Option<LiveEvent> {
    match update {
        Update::NewMessage(message) => {
            let info = message_info(&message, 0);
            let peer = message.peer_id();
            let sender_peer = match message
                .sender_id()
                .filter(|sender| sender.kind() == PeerKind::User)
            {
                Some(sender) => message
                    .sender_ref()
                    .await
                    .ok()
                    .flatten()
                    .map(|reference| (sender, reference)),
                None => None,
            };
            let download = info
                .media
                .is_some()
                .then(|| Box::new(DownloadableMessage::from_message(message.into_inner())));
            Some(LiveEvent::NewMessage {
                peer,
                message: info,
                sender_peer,
                download,
            })
        }
        Update::MessageEdited(message) => Some(LiveEvent::MessageEdited {
            peer: message.peer_id(),
            message: message_info(&message, 0),
        }),
        Update::MessageDeleted(update) => {
            let scope = match update.channel_id() {
                Some(id) => DeleteScope::Channel(PeerId::channel(id)?),
                None => DeleteScope::NonChannel,
            };
            Some(LiveEvent::MessagesDeleted {
                scope,
                ids: update.messages().to_vec(),
            })
        }
        other => match other.raw() {
            tl::enums::Update::MessageId(id) => Some(LiveEvent::MessageId {
                nonce: id.random_id,
                id: id.id,
            }),
            tl::enums::Update::ReadHistoryOutbox(update) => Some(LiveEvent::OutboxRead {
                peer: PeerId::from(update.peer.clone()),
                max_id: update.max_id,
            }),
            tl::enums::Update::ReadChannelOutbox(update) => Some(LiveEvent::OutboxRead {
                peer: PeerId::channel(update.channel_id)?,
                max_id: update.max_id,
            }),
            tl::enums::Update::MessageReactions(update) => Some(LiveEvent::Reactions {
                peer: PeerId::from(update.peer.clone()),
                message_id: update.msg_id,
                reactions: super::client::reactions_from(&update.reactions),
            }),
            tl::enums::Update::UserTyping(update) => {
                typing(PeerId::user(update.user_id), &update.action)
            }
            tl::enums::Update::UserStatus(update) => Some(LiveEvent::Presence {
                peer: PeerId::user(update.user_id)?,
                status: (&update.status).into(),
            }),
            tl::enums::Update::ChatUserTyping(update) => {
                typing(PeerId::chat(update.chat_id), &update.action)
            }
            tl::enums::Update::ChannelUserTyping(update) => {
                typing(PeerId::channel(update.channel_id), &update.action)
            }
            _ => None,
        },
    }
}

fn typing(peer: Option<PeerId>, action: &tl::enums::SendMessageAction) -> Option<LiveEvent> {
    use tl::enums::SendMessageAction::{SendMessageCancelAction, SendMessageTypingAction};
    let active = match action {
        SendMessageTypingAction => true,
        SendMessageCancelAction => false,
        _ => return None,
    };
    Some(LiveEvent::Typing {
        peer: peer?,
        active,
    })
}

/// Consume one update stream until it fails.
///
/// Grammers needs `iter_dialogs` to have run at least once so peers are
/// persisted before gaps can be resolved. Returns an error on any stream
/// failure; the caller is responsible for the reconnect and backoff.
pub async fn stream_once(
    client: Client,
    updates: mpsc::Receiver<UpdatesLike>,
    events: &mpsc::Sender<LiveEvent>,
) -> Result<()> {
    let mut stream = client
        .stream_updates(updates, UpdatesConfiguration { catch_up: true })
        .await
        .map_err(|err| anyhow::anyhow!("subscribe to updates: {err}"))?;

    loop {
        let update = stream.next().await.context("read update")?;
        if let Some(event) = classify(update).await {
            events.send(event).await.context("update receiver closed")?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{LiveEvent, RECONNECT_DELAY};

    #[test]
    fn reconnect_delay_is_five_seconds() {
        assert_eq!(RECONNECT_DELAY, Duration::from_secs(5));
    }

    #[test]
    fn live_events_travel_over_the_channel() {
        let (tx, rx) = mpsc::channel();
        tx.send(LiveEvent::MessagesDeleted {
            scope: super::DeleteScope::NonChannel,
            ids: vec![1],
        })
        .expect("send event");
        assert!(matches!(
            rx.try_recv(),
            Ok(LiveEvent::MessagesDeleted { .. })
        ));
    }
}
