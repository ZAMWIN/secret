//! Coalesce "mark as read" requests per chat.
//!
//! Every incoming message in the open chat asks the server to advance the read
//! cursor. Sending one request per message floods the connection and blocks the
//! worker loop, so targets are collapsed to the highest id and at most one
//! request per chat is in flight at a time.

use std::collections::{HashMap, HashSet};

use crate::model::{ChatId, MsgId};

/// Highest pending read target per chat plus the id currently in flight.
#[derive(Debug, Default)]
pub struct ReadQueue {
    pending: HashMap<ChatId, MsgId>,
    in_flight: HashMap<ChatId, MsgId>,
    /// Chats whose in-flight target is already the one permitted retry.
    retried: HashSet<ChatId>,
}

impl ReadQueue {
    /// Record a new target and return the id to send now, if the chat is idle.
    ///
    /// A target at or below the highest id already sent or queued for this chat
    /// is dropped: a read cursor must never move backwards.
    pub fn push(&mut self, chat: ChatId, id: MsgId) -> Option<MsgId> {
        let highest = self
            .in_flight
            .get(&chat)
            .copied()
            .max(self.pending.get(&chat).copied());
        if highest.is_none_or(|highest| id > highest) {
            self.pending.insert(chat, id);
        }
        self.take(chat)
    }

    /// Mark the in-flight request for `chat` as done and hand over the next
    /// target if messages arrived while it was running.
    pub fn finished(&mut self, chat: ChatId) -> Option<MsgId> {
        self.in_flight.remove(&chat);
        self.retried.remove(&chat);
        self.take(chat)
    }

    /// Mark the in-flight request for `chat` as failed and decide what goes
    /// next, returning the id to send and whether it is a retry.
    ///
    /// A higher target queued while the failed request ran supersedes it and
    /// is a fresh request, not a retry. Otherwise the failed target is sent
    /// exactly once more; a second failure drains the chat and clears the
    /// retry marker, so a permanently failing RPC cannot loop forever.
    pub fn finish_failed(&mut self, chat: ChatId) -> Option<(MsgId, bool)> {
        let failed = self.in_flight.remove(&chat)?;
        if let Some(next) = self.pending.remove(&chat) {
            self.retried.remove(&chat);
            self.in_flight.insert(chat, next);
            return Some((next, false));
        }
        if !self.retried.insert(chat) {
            self.retried.remove(&chat);
            return None;
        }
        self.in_flight.insert(chat, failed);
        Some((failed, true))
    }

    fn take(&mut self, chat: ChatId) -> Option<MsgId> {
        if self.in_flight.contains_key(&chat) {
            return None;
        }
        let id = self.pending.remove(&chat)?;
        self.in_flight.insert(chat, id);
        Some(id)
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

    #[test]
    fn an_equal_target_is_not_sent_twice() {
        let mut queue = ReadQueue::default();

        assert_eq!(queue.push(10, 8), Some(8));
        assert_eq!(queue.push(10, 8), None);
        assert_eq!(queue.finished(10), None);
    }

    #[test]
    fn a_failed_target_is_retried_exactly_once() {
        let mut queue = ReadQueue::default();

        assert_eq!(queue.push(10, 5), Some(5));
        assert_eq!(queue.finish_failed(10), Some((5, true)));
        assert_eq!(queue.finish_failed(10), None);
        // The exhausted retry leaves the chat usable for a fresh target.
        assert_eq!(queue.push(10, 6), Some(6));
        assert_eq!(queue.finish_failed(10), Some((6, true)));
    }

    #[test]
    fn a_pending_higher_target_supersedes_the_failed_one() {
        let mut queue = ReadQueue::default();

        assert_eq!(queue.push(10, 5), Some(5));
        assert_eq!(queue.push(10, 7), None);
        // The queued higher target is fresh, so it keeps its own retry.
        assert_eq!(queue.finish_failed(10), Some((7, false)));
        assert_eq!(queue.finish_failed(10), Some((7, true)));
        assert_eq!(queue.finish_failed(10), None);
    }

    #[test]
    fn a_successful_retry_clears_the_retry_marker() {
        let mut queue = ReadQueue::default();

        assert_eq!(queue.push(10, 5), Some(5));
        assert_eq!(queue.finish_failed(10), Some((5, true)));
        assert_eq!(queue.push(10, 9), None);
        assert_eq!(queue.finished(10), Some(9));
        assert_eq!(queue.finish_failed(10), Some((9, true)));
    }
}
