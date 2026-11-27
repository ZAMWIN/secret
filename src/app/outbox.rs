//! Pending text sends, keyed by nonce until acknowledged by Telegram.

use anyhow::{ensure, Result};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinSet;

use crate::tg::transport::{SentText, TgClient};
use crate::tg::{client::optimistic_message, MessageInfo, PeerId};
use crate::ui::AppEvent;
use crate::utils::date_format;
use tg_rs::text_send::Acknowledgement;

use super::{requests, status_error, AppState};

const MAX_PENDING: usize = 100;

#[derive(Default)]
pub(super) struct Outbox(Vec<(PeerId, MessageInfo)>);

impl Outbox {
    fn insert(&mut self, peer: PeerId, message: MessageInfo) {
        self.0.push((peer, message));
    }

    pub(super) fn messages(&self, peer: PeerId) -> impl Iterator<Item = &MessageInfo> {
        self.0
            .iter()
            .filter_map(move |(chat, message)| (*chat == peer).then_some(message))
    }

    fn fail(&mut self, nonce: i64) -> Option<(PeerId, MessageInfo)> {
        let (peer, message) = self
            .0
            .iter_mut()
            .find(|(_, message)| message.random_id == nonce)?;
        message.failed = true;
        Some((*peer, message.clone()))
    }

    fn retry(&mut self, peer: PeerId, id: i32) -> Option<MessageInfo> {
        let (_, message) = self
            .0
            .iter_mut()
            .find(|(chat, message)| *chat == peer && message.id == id && message.failed)?;
        message.failed = false;
        Some(message.clone())
    }

    fn accept(&mut self, nonce: i64) -> Option<(PeerId, MessageInfo)> {
        let index = self
            .0
            .iter()
            .position(|(_, message)| message.random_id == nonce)?;
        Some(self.0.remove(index))
    }

    pub(super) fn dismiss(&mut self, peer: PeerId, id: i32) -> Option<i64> {
        let nonce = self
            .messages(peer)
            .find(|message| message.id == id && message.failed)?
            .random_id;
        self.accept(nonce)?;
        Some(nonce)
    }
}

pub(super) type SendResult = (i64, Result<Acknowledgement>);

pub(super) enum Text<'a> {
    New {
        body: &'a str,
        reply_to: Option<i32>,
    },
    Retry(i32),
}

/// Publish the pending bubble before running the transport job off the worker.
pub(super) fn start(
    transport: impl TgClient,
    chat: &str,
    text: Text<'_>,
    state: &mut AppState,
    events: &UnboundedSender<AppEvent>,
    jobs: &mut JoinSet<SendResult>,
) -> Result<()> {
    use crate::tg::client::chat_key;

    let index = state
        .selected()
        .ok_or_else(|| anyhow::anyhow!("select a chat before sending"))?;
    let peer = state
        .dialog(index)
        .map(|dialog| dialog.peer)
        .ok_or_else(|| anyhow::anyhow!("selected chat is unavailable"))?;
    ensure!(
        chat_key(peer.id) == chat,
        "conversation changed before sending"
    );
    let pending = match text {
        Text::New { body, reply_to } => {
            let body = body.trim();
            ensure!(!body.is_empty(), "message is empty");
            ensure!(
                state.outbox.0.len() < MAX_PENDING,
                "too many pending messages"
            );
            let mut pending = loop {
                let nonce = rand::random::<i64>();
                let message = optimistic_message(body, nonce);
                if nonce != 0
                    && !state
                        .outbox
                        .0
                        .iter()
                        .any(|(_, other)| other.random_id == nonce || other.id == message.id)
                {
                    break message;
                }
            };
            pending.reply_to = reply_to;
            state.outbox.insert(peer.id, pending.clone());
            pending
        }
        Text::Retry(id) => state
            .outbox
            .retry(peer.id, id)
            .ok_or_else(|| anyhow::anyhow!("message is no longer awaiting retry"))?,
    };
    if let Some((delta, change)) = state.apply_message(peer.id, &pending) {
        requests::emit_message_change(events, index, delta, change);
    }
    jobs.spawn(async move {
        let nonce = pending.random_id;
        let result = transport
            .send(SentText {
                peer,
                random_id: nonce,
                text: pending.text,
                reply_to: pending.reply_to,
            })
            .await;
        (nonce, result)
    });
    Ok(())
}

/// Apply both RPC and stream acknowledgements through the same nonce lookup.
pub(super) async fn finish(
    (nonce, result): SendResult,
    state: &mut AppState,
    events: &UnboundedSender<AppEvent>,
) {
    let accepted = {
        match result {
            Err(err) => {
                if let Some((peer, message)) = state.outbox.fail(nonce) {
                    if state.selected_peer == Some(peer) {
                        if let Some((delta, change)) = state.apply_message(peer, &message) {
                            requests::emit_message_change(
                                events,
                                delta.from.unwrap_or(0),
                                delta,
                                change,
                            );
                        }
                    }
                    status_error(err, events);
                }
                return;
            }
            Ok(ack) => {
                let Some((peer, mut message)) = state.outbox.accept(nonce) else {
                    return;
                };
                if state.selected_peer == Some(peer) {
                    if let Some(server) = state
                        .messages()
                        .iter()
                        .find(|row| row.id == ack.id)
                        .cloned()
                    {
                        message = server;
                        if let (Some(row), Some(index)) =
                            (state.remove_message(peer, nonce), state.selected())
                        {
                            let _ = events.send(AppEvent::DeleteMessage { index, row });
                        }
                    }
                }
                message.id = ack.id;
                message.failed = false;
                if let Some(date) = ack.date {
                    message.date = date;
                    message.date_label = date_format::format_date(date);
                }
                if let Some((delta, change)) = state.apply_message(peer, &message) {
                    requests::emit_message_change(events, delta.from.unwrap_or(0), delta, change);
                }
                (peer, message)
            }
        }
    };
    requests::index_messages(state, accepted.0, vec![accepted.1]).await;
    let _ = events.send(AppEvent::Status("Message sent".into()));
}

#[cfg(test)]
mod tests {
    use super::Outbox;
    use crate::tg::{client::optimistic_message, PeerId};

    #[test]
    fn retry_preserves_nonce_and_reply_target() {
        let peer = PeerId::user(1).unwrap();
        let mut outbox = Outbox::default();
        let mut pending = optimistic_message("same text", 71);
        pending.reply_to = Some(4);
        outbox.insert(peer, pending.clone());
        assert!(outbox.retry(peer, pending.id).is_none());
        assert!(outbox.fail(71).unwrap().1.failed);
        let retried = outbox.retry(peer, pending.id).unwrap();
        assert_eq!(retried, pending);
        assert!(outbox.retry(peer, pending.id).is_none());
        assert_eq!(outbox.accept(71).unwrap(), (peer, pending));
        assert!(outbox.accept(71).is_none());
    }
}
