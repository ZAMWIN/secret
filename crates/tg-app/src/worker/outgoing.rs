//! Keep ambiguous outgoing echoes private until a send supplies its server id.

use super::{DeleteScope, Delta, Message, SendState, State, TgClient, Worker};
use crate::model::{ChatId, MsgId};
use std::collections::VecDeque;
use tokio::time::{Duration, Instant};

// A slow send must not indefinitely hide new posts from another device.
const ECHO_WAIT: Duration = Duration::from_secs(2);
const MAX_ECHOES: usize = 64;

#[derive(Default)]
pub(super) struct Outgoing {
    local_ids: VecDeque<((ChatId, MsgId), i64)>,
    echoes: VecDeque<(Instant, Message)>,
}

fn sending(rows: &[Message]) -> bool {
    rows.iter()
        .rev()
        .take_while(|row| row.id < 0)
        .any(|row| row.state == SendState::Sending)
}

fn keep_delivery(row: &mut Message, old: &Message) {
    if old.state == SendState::Read && row.state == SendState::Sent {
        row.state = SendState::Read;
    }
    if !row.edited
        && !old.edited
        && row.media_image.is_none()
        && old.media_image.is_some()
        && old.media == row.media
        && old.media_dimensions == row.media_dimensions
        && (row.media_path.is_none() || row.media_path == old.media_path)
    {
        row.media_image.clone_from(&old.media_image);
        row.media_path.clone_from(&old.media_path);
    }
}

impl Outgoing {
    pub(super) fn clear_chat(&mut self, chat: ChatId) {
        self.echoes.retain(|(_, row)| row.chat_id != chat);
        self.local_ids.retain(|((id, _), _)| *id != chat);
    }

    pub(super) fn mark_read(&mut self, chat: ChatId, through: MsgId) {
        for (_, row) in &mut self.echoes {
            if row.chat_id == chat && row.id <= through && row.state == SendState::Sent {
                row.state = SendState::Read;
            }
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.echoes.front().map(|(at, _)| *at)
    }

    pub(super) fn get_mut(&mut self, chat: ChatId, id: MsgId) -> Option<&mut Message> {
        self.echoes
            .iter_mut()
            .map(|(_, row)| row)
            .find(|row| (row.chat_id, row.id) == (chat, id))
    }

    pub(super) fn prepare(&mut self, state: &State, delta: &mut Delta) -> bool {
        match delta {
            Delta::MessageUpsert(row) => return self.ready(state, row),
            Delta::Messages {
                messages,
                prepend: true,
                ..
            } => {
                messages.retain_mut(|row| row.state == SendState::Sent || self.ready(state, row));
            }
            Delta::Messages {
                chat_id, messages, ..
            } => {
                // A stale page can still contain a local id after the ACK. Keep
                // its confirmed row unless the page supplies a newer copy.
                let mut confirmed = Vec::new();
                messages.retain_mut(|row| {
                    if let Some(token) = self.local_token(row) {
                        if let Some(old) = state.messages.get(chat_id).and_then(|rows| {
                            rows.iter().find(|old| old.id > 0 && old.random_id == token)
                        }) {
                            confirmed.push(old);
                        }
                        return false;
                    }
                    self.ready(state, row)
                });
                for old in confirmed {
                    if !messages.iter().any(|row| row.id == old.id) {
                        messages.push(old.clone());
                    }
                }
            }
            Delta::MessagesAppend { messages, .. } => {
                messages.retain_mut(|row| self.ready(state, row));
            }
            Delta::MessageViews {
                chat_id,
                message_id,
                views,
            } => {
                if let Some(row) = self.get_mut(*chat_id, *message_id) {
                    row.views = (*views).max(0);
                    return false;
                }
            }
            Delta::Reactions {
                chat_id,
                message_id,
                reactions,
            } => {
                if let Some(row) = self.get_mut(*chat_id, *message_id) {
                    row.reactions = std::mem::take(reactions);
                    return false;
                }
            }
            Delta::MessagesRemoved { scope, ids } => {
                self.echoes
                    .retain(|(_, row)| !scope.matches(row.chat_id) || !ids.contains(&row.id));
            }
            Delta::ChatRemoved(chat) => self.clear_chat(*chat),
            Delta::SignedOut => *self = Self::default(),
            Delta::CacheCleared => {
                for (_, row) in &mut self.echoes {
                    row.media_path = None;
                    row.media_image = None;
                }
            }
            _ => {}
        }
        true
    }

    fn local_token(&self, row: &Message) -> Option<i64> {
        if !row.outgoing
            || row.id <= 0
            || !matches!(row.state, SendState::Sending | SendState::Failed)
        {
            return None;
        }
        self.local_ids
            .iter()
            .rev()
            .find_map(|(key, token)| (*key == (row.chat_id, row.id)).then_some(*token))
    }

    fn ready(&mut self, state: &State, row: &mut Message) -> bool {
        if !row.outgoing || row.id <= 0 {
            return true;
        }
        let key = (row.chat_id, row.id);
        if self.local_token(row).is_some() {
            return false;
        }
        let existing = self
            .echoes
            .iter()
            .position(|(_, old)| (old.chat_id, old.id) == key);
        if row.random_id != 0 {
            if let Some((_, mut server)) = existing.and_then(|i| self.echoes.remove(i)) {
                keep_delivery(&mut server, row);
                server.random_id = row.random_id;
                if server.state != SendState::Read {
                    server.state = row.state;
                }
                server.date = row.date;
                *row = server;
            }
            return true;
        }
        if let Some(i) = existing {
            let old = &mut self.echoes[i].1;
            keep_delivery(row, old);
            std::mem::swap(old, row);
            return false;
        }
        let Some(feed) = state.messages.get(&row.chat_id) else {
            return true;
        };
        if let Some(old) = feed.iter().find(|old| old.id == row.id) {
            keep_delivery(row, old);
            return true;
        }
        if !sending(feed) || self.echoes.len() >= MAX_ECHOES {
            return true;
        }
        self.echoes
            .push_back((Instant::now() + ECHO_WAIT, row.clone()));
        false
    }
}

impl<C: TgClient> Worker<C> {
    pub(super) fn register_local(&mut self, chat: ChatId, local: MsgId, token: i64) {
        let Some(feed) = self.state.messages.get(&chat) else {
            return;
        };
        if !feed.iter().any(|row| row.id < 0 && row.random_id == token) {
            return;
        }
        self.outgoing.local_ids.push_back(((chat, local), token));
        if self.outgoing.local_ids.len() > super::HISTORY_CAP {
            self.outgoing.local_ids.pop_front();
        }
        self.outgoing
            .echoes
            .retain(|(_, row)| (row.chat_id, row.id) != (chat, local));
        if feed
            .iter()
            .any(|row| row.id == local && row.state != SendState::Sent)
        {
            self.apply(Delta::MessagesRemoved {
                scope: DeleteScope::Chat(chat),
                ids: vec![local],
            });
        }
    }

    pub(super) fn flush_outgoing(&mut self) {
        let now = Instant::now();
        let mut i = 0;
        while let Some((deadline, row)) = self.outgoing.echoes.get(i) {
            if *deadline > now
                && self
                    .state
                    .messages
                    .get(&row.chat_id)
                    .is_some_and(|feed| sending(feed))
            {
                i += 1;
            } else if let Some((_, row)) = self.outgoing.echoes.remove(i) {
                self.publish(Delta::MessageUpsert(row));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock::MockTg, LiveEvent};
    use tokio::sync::mpsc;

    fn fixture() -> Worker<MockTg> {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        Worker::new(mock.clone(), mock.subscribe(), rx, out)
    }

    #[tokio::test]
    async fn stale_pending_history_after_ack_keeps_the_confirmed_row() {
        let mut worker = fixture();
        worker.send_to(13, "same".into(), None);
        let sent = worker.sends.recv().await.expect("send");
        let id = sent.result.as_ref().expect("server id").id;
        let mut pending = sent.message.clone();
        worker.register_local(13, 42, pending.random_id);
        pending.id = 42;
        pending.random_id = 0;
        worker.finish_send(sent);

        for _ in 0..2 {
            worker.apply(Delta::Messages {
                chat_id: 13,
                messages: vec![pending.clone()],
                prepend: false,
            });
            let rows = &worker.state.messages[&13];
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].id, rows[0].state), (id, SendState::Sent));
        }
    }

    #[tokio::test]
    async fn read_receipt_before_ack_survives_confirmation_and_repeated_echo() {
        let mut worker = fixture();
        worker.send_to(13, "same".into(), None);
        let sent = worker.sends.recv().await.expect("send");
        let id = sent.result.as_ref().expect("server id").id;
        let mut echo = sent.message.clone();
        echo.id = id;
        echo.random_id = 0;
        echo.state = SendState::Sent;
        worker
            .live_event(LiveEvent::FeedMessage(echo.clone()))
            .await;
        worker.live_event(LiveEvent::Read { chat_id: 13, id }).await;
        worker.finish_send(sent);
        assert_eq!(worker.state.messages[&13][0].state, SendState::Read);
        worker.live_event(LiveEvent::FeedMessage(echo)).await;
        assert_eq!(worker.state.messages[&13][0].state, SendState::Read);
    }

    #[tokio::test]
    async fn delayed_ack_after_timeout_keeps_the_read_server_row() {
        let mut worker = fixture();
        worker.send_to(13, "same".into(), None);
        let sent = worker.sends.recv().await.expect("send");
        let id = sent.result.as_ref().expect("server id").id;
        let mut echo = sent.message.clone();
        echo.id = id;
        echo.random_id = 0;
        echo.state = SendState::Sent;
        worker.live_event(LiveEvent::FeedMessage(echo)).await;
        worker.outgoing.echoes[0].0 = Instant::now();
        worker.flush_outgoing();
        worker.live_event(LiveEvent::Read { chat_id: 13, id }).await;
        worker.finish_send(sent);
        assert_eq!(worker.state.messages[&13].len(), 1);
        assert_eq!(worker.state.messages[&13][0].state, SendState::Read);
    }

    #[tokio::test]
    async fn out_of_order_echo_before_ack_keeps_both_identical_sends() {
        let mut worker = fixture();
        worker.send_to(13, "same".into(), None);
        let first = worker.sends.recv().await.expect("first send");
        worker.send_to(13, "same".into(), None);
        let second = worker.sends.recv().await.expect("second send");
        worker.finish_send(second);
        let mut echo = first.message.clone();
        echo.id = first.result.as_ref().expect("server id").id;
        echo.state = SendState::Sent;
        echo.random_id = 0;
        worker.live_event(LiveEvent::FeedMessage(echo)).await;
        let id = first.result.as_ref().expect("first id").id;
        worker
            .live_event(LiveEvent::MessageViews {
                chat_id: 13,
                message_id: id,
                views: 12,
            })
            .await;
        assert_eq!(worker.state.messages[&13].len(), 2);
        worker.finish_send(first);
        let rows = &worker.state.messages[&13];
        assert_eq!(rows.len(), 2);
        assert!(rows[0].id < rows[1].id);
        assert_eq!(rows[0].views, 12);
    }

    #[tokio::test]
    async fn a_late_echo_keeps_the_preview_and_history_keeps_it_on_reopen() {
        let mut worker = fixture();
        worker.attach(13, "photo.jpg".into());
        let outcome = worker.uploads.recv().await.expect("upload");
        let server = outcome.result.as_ref().expect("file accepted").clone();
        worker.finish_upload(outcome);
        let image = std::sync::Arc::new(crate::model::RasterImage {
            width: 1,
            height: 1,
            rgba: std::sync::Arc::from([1, 2, 3, 4]),
        });
        worker
            .live_event(LiveEvent::MediaReady {
                chat_id: 13,
                message_id: server.id,
                path: "preview.jpg".into(),
                image: Some(image.clone()),
            })
            .await;
        worker.live_event(LiveEvent::FeedMessage(server)).await;
        assert_eq!(
            worker.state.messages[&13][0].media_image.as_ref(),
            Some(&image)
        );
        worker.select_chat(13).await;
        assert_eq!(
            worker.state.open_messages()[0].media_image.as_ref(),
            Some(&image)
        );
    }

    #[tokio::test]
    async fn a_registered_local_id_is_scoped_to_one_chat_even_after_failure() {
        let mut worker = fixture();
        worker.send_to(13, "same".into(), None);
        let mut local = worker.state.messages[&13][0].clone();
        let token = local.random_id;
        local.id = 42;
        local.random_id = 0;
        worker
            .live_event(LiveEvent::SendRegistered {
                chat_id: 13,
                local_id: 42,
                random_id: token,
            })
            .await;
        worker
            .live_event(LiveEvent::SendFailed {
                random_id: token,
                code: 406,
                error: String::new(),
            })
            .await;
        local.state = SendState::Failed;
        worker.live_event(LiveEvent::Edited(local.clone())).await;
        assert_eq!(worker.state.messages[&13].len(), 1);
        assert_eq!(worker.state.messages[&13][0].state, SendState::Failed);
        local.chat_id = 14;
        worker.live_event(LiveEvent::Edited(local)).await;
        assert_eq!(worker.state.messages[&14][0].id, 42);
    }

    #[tokio::test]
    async fn deletion_before_ack_clears_the_echo_and_its_placeholder() {
        let mut worker = fixture();
        worker.attach(13, "photo.jpg".into());
        let outcome = worker.uploads.recv().await.expect("upload");
        let server = outcome.result.as_ref().expect("file accepted").clone();
        let id = server.id;
        worker.live_event(LiveEvent::FeedMessage(server)).await;
        worker
            .live_event(LiveEvent::Deleted {
                scope: DeleteScope::Chat(13),
                ids: vec![id],
            })
            .await;
        worker.finish_upload(outcome);
        assert!(worker.state.messages[&13].is_empty());
        assert!(worker.outgoing.echoes.is_empty());
    }

    #[tokio::test]
    async fn removed_chat_cannot_republish_a_buffered_echo_after_failure() {
        let mut worker = fixture();
        worker.send_to(13, "same".into(), None);
        let mut other = worker.state.messages[&13][0].clone();
        let token = other.random_id;
        other.id = 42;
        other.state = SendState::Sent;
        other.random_id = 0;
        worker.live_event(LiveEvent::FeedMessage(other)).await;
        worker.apply(Delta::ChatRemoved(13));
        worker
            .live_event(LiveEvent::SendFailed {
                random_id: token,
                code: 406,
                error: String::new(),
            })
            .await;
        assert!(worker.state.messages[&13].iter().all(|row| row.id < 0));
    }

    #[tokio::test]
    async fn unrelated_echo_expires_during_a_stalled_send() {
        let mut worker = fixture();
        worker.send_to(13, "same".into(), None);
        let mut other = worker.state.messages[&13][0].clone();
        other.id = 42;
        other.state = SendState::Sent;
        other.random_id = 0;
        worker.live_event(LiveEvent::FeedMessage(other)).await;
        assert_eq!(worker.state.messages[&13].len(), 1);
        worker.outgoing.echoes[0].0 = Instant::now();
        worker.flush_outgoing();
        assert_eq!(worker.state.messages[&13].len(), 2);
        assert_eq!(worker.state.messages[&13][0].id, 42);
    }
}
