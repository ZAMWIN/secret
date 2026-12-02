//! Coalesce "mark as read" requests per chat.
//!
//! Every incoming message in the open chat asks the server to advance the read
//! cursor. Sending one request per message floods the connection and blocks the
//! worker loop, so targets are collapsed to the highest id and at most one
//! request per chat is in flight at a time.

use std::collections::{HashMap, HashSet};

use crate::model::{ChatId, MsgId};

/// Highest pending read target per chat plus the chats with a request in flight.
#[derive(Debug, Default)]
pub struct ReadQueue {
    pending: HashMap<ChatId, MsgId>,
    in_flight: HashSet<ChatId>,
}

impl ReadQueue {
    /// Record a new target and return the id to send now, if the chat is idle.
    pub fn push(&mut self, chat: ChatId, id: MsgId) -> Option<MsgId> {
        let pending = self.pending.entry(chat).or_insert(id);
        if id > *pending {
            *pending = id;
        }
        self.take(chat)
    }

    /// Mark the in-flight request for `chat` as done and hand over the next
    /// target if messages arrived while it was running.
    pub fn finished(&mut self, chat: ChatId) -> Option<MsgId> {
        self.in_flight.remove(&chat);
        self.take(chat)
    }

    fn take(&mut self, chat: ChatId) -> Option<MsgId> {
        if !self.in_flight.insert(chat) {
            return None;
        }
        match self.pending.remove(&chat) {
            Some(id) => Some(id),
            None => {
                self.in_flight.remove(&chat);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_collapses_to_one_request_per_chat() {
        let mut queue = ReadQueue::default();

        assert_eq!(queue.push(10, 5), Some(5));
        assert_eq!(queue.push(10, 6), None);
        assert_eq!(queue.push(10, 7), None);
        // The finished request hands over only the highest target.
        assert_eq!(queue.finished(10), Some(7));
        assert_eq!(queue.finished(10), None);
    }

    #[test]
    fn chats_are_independent() {
        let mut queue = ReadQueue::default();

        assert_eq!(queue.push(10, 5), Some(5));
        assert_eq!(queue.push(11, 9), Some(9));
        assert_eq!(queue.finished(10), None);
        assert_eq!(queue.finished(11), None);
    }

    #[test]
    fn a_lower_target_never_moves_the_cursor_back() {
        let mut queue = ReadQueue::default();

        assert_eq!(queue.push(10, 8), Some(8));
        assert_eq!(queue.push(10, 3), None);
        assert_eq!(queue.finished(10), None);
    }
}
