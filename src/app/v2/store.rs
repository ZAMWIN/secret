//! In-memory history and idempotent optimistic-send reconciliation.

use std::collections::HashMap;

use crate::transport::{ChatId, SentText, TgEvent};

/// Local nonces and server message IDs occupy separate namespaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKey {
    Local(i64),
    Server(i32),
}

/// Delivery state to present in the message row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendState {
    Sending,
    Failed,
    Accepted,
}

/// Immutable history row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub key: MessageKey,
    pub text: String,
    pub outgoing: bool,
    pub state: SendState,
}

/// Minimal changes the view can apply by stable keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    History {
        chat: ChatId,
        messages: Vec<Message>,
    },
    Upsert {
        chat: ChatId,
        message: Message,
    },
    Confirm {
        chat: ChatId,
        nonce: i64,
        id: i32,
    },
    Remove {
        chat: ChatId,
        key: MessageKey,
    },
    Offline,
}

/// Owned exclusively by the application worker.
#[derive(Debug, Default)]
pub struct Store {
    history: HashMap<ChatId, Vec<Message>>,
    pending: HashMap<i64, ChatId>,
}

impl Store {
    /// Current rows, in insertion order.
    pub fn messages(&self, chat: ChatId) -> &[Message] {
        self.history.get(&chat).map_or(&[], Vec::as_slice)
    }

    pub(super) fn start(&mut self, send: &SentText) -> Delta {
        self.pending.insert(send.random_id, send.chat);
        self.upsert(
            send.chat,
            Message {
                key: MessageKey::Local(send.random_id),
                text: send.text.clone(),
                outgoing: true,
                state: SendState::Sending,
            },
        )
    }

    pub(super) fn retry(&self, chat: ChatId, nonce: i64) -> Option<SentText> {
        let message = self
            .messages(chat)
            .iter()
            .find(|m| m.key == MessageKey::Local(nonce) && m.state == SendState::Failed)?;
        Some(SentText {
            chat,
            random_id: nonce,
            text: message.text.clone(),
        })
    }

    pub(super) fn remove_failed(&mut self, chat: ChatId, nonce: i64) -> Option<Delta> {
        let rows = self.history.get_mut(&chat)?;
        let key = MessageKey::Local(nonce);
        let index = rows
            .iter()
            .position(|m| m.key == key && m.state == SendState::Failed)?;
        rows.remove(index);
        self.pending.remove(&nonce);
        Some(Delta::Remove { chat, key })
    }

    pub(super) fn fail(&mut self, chat: ChatId, nonce: i64) -> Option<Delta> {
        let key = MessageKey::Local(nonce);
        let row = self
            .history
            .get_mut(&chat)?
            .iter_mut()
            .find(|m| m.key == key)?;
        row.state = SendState::Failed;
        Some(Delta::Upsert {
            chat,
            message: row.clone(),
        })
    }

    pub(super) fn has_nonce(&self, nonce: i64) -> bool {
        self.pending.contains_key(&nonce)
    }

    /// Apply a protocol event. Duplicate acknowledgements have no effect.
    pub fn apply(&mut self, event: TgEvent) -> Option<Delta> {
        match event {
            TgEvent::NewText {
                chat,
                id,
                text,
                outgoing,
            } if id > 0 => {
                let message = Message {
                    key: MessageKey::Server(id),
                    text,
                    outgoing,
                    state: SendState::Accepted,
                };
                Some(self.upsert(chat, message))
            }
            TgEvent::MessageId { nonce, id } if id > 0 => self.confirm(nonce, id),
            TgEvent::Offline => Some(Delta::Offline),
            _ => None,
        }
    }

    fn confirm(&mut self, nonce: i64, id: i32) -> Option<Delta> {
        let chat = self.pending.remove(&nonce)?;
        let rows = self.history.get_mut(&chat)?;
        let key = MessageKey::Server(id);
        let local = rows
            .iter()
            .position(|row| row.key == MessageKey::Local(nonce))?;
        if rows.iter().any(|row| row.key == key) {
            rows.remove(local);
        } else {
            rows[local].key = key;
            rows[local].state = SendState::Accepted;
        }
        Some(Delta::Confirm { chat, nonce, id })
    }

    fn upsert(&mut self, chat: ChatId, message: Message) -> Delta {
        let rows = self.history.entry(chat).or_default();
        if let Some(row) = rows.iter_mut().find(|row| row.key == message.key) {
            *row = message.clone();
        } else {
            rows.push(message.clone());
        }
        Delta::Upsert { chat, message }
    }
}

#[cfg(test)]
mod tests {
    use super::{Store, TgEvent};

    #[test]
    fn unknown_ack_is_ignored() {
        assert!(Store::default()
            .apply(TgEvent::MessageId { nonce: 1, id: 2 })
            .is_none());
    }
}
