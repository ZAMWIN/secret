//! Byte budget across resident message histories, shared by worker and UI snapshots.

use super::{ChatId, Delta, Message, MsgId, SendState};
use std::collections::{BTreeMap, HashSet, VecDeque};

// Twenty 720px square previews, with headroom for a visible window and prefetch.
const BUDGET: usize = 40 * 1024 * 1024;

#[derive(Default, Debug, Clone)]
pub(super) struct Previews {
    recent: VecDeque<(ChatId, MsgId)>,
    pub(super) revision: u64,
}

fn cached(m: &Message) -> bool {
    m.id > 0 && matches!(m.state, SendState::Sent | SendState::Read) && m.media_image.is_some()
}

impl Previews {
    fn touch(&mut self, key: (ChatId, MsgId)) {
        if let Some(at) = self.recent.iter().position(|k| *k == key) {
            self.recent.remove(at);
        }
        self.recent.push_front(key);
    }

    /// Track row keys only. The post-merge pass also drops stale page and ACK keys.
    pub(super) fn record(&mut self, delta: &Delta) -> bool {
        match delta {
            Delta::Messages { messages, .. } | Delta::MessagesAppend { messages, .. } => {
                for m in messages.iter().filter(|m| cached(m)) {
                    self.touch((m.chat_id, m.id));
                }
            }
            Delta::MessageUpsert(m) if cached(m) => self.touch((m.chat_id, m.id)),
            Delta::PreviewsSeen { chat_id, ids } => {
                for &id in ids {
                    self.touch((*chat_id, id));
                }
                return false;
            }
            _ => return false,
        }
        !self.recent.is_empty()
    }

    pub(super) fn trim(
        &mut self,
        histories: &mut BTreeMap<ChatId, Vec<Message>>,
        selected: Option<ChatId>,
    ) {
        let mut remaining = BUDGET;
        let mut kept = HashSet::with_capacity(self.recent.len());
        self.recent.retain(|&(chat, id)| {
            let Some(rows) = histories.get_mut(&chat) else {
                return false;
            };
            // Positive server IDs sort before local placeholders in message_order.
            let at = rows.partition_point(|r| r.id > 0 && r.id < id);
            let Some(row) = rows.get_mut(at).filter(|r| r.id == id && cached(r)) else {
                return false;
            };
            let Some(image) = &row.media_image else {
                return false;
            };
            let pixels = image.rgba.as_ptr();
            if kept.contains(&pixels) {
                return true;
            }
            if let Some(left) = remaining.checked_sub(image.rgba.len()) {
                kept.insert(pixels);
                remaining = left;
                return true;
            }
            row.media_image = None;
            if Some(chat) == selected {
                self.revision = self.revision.wrapping_add(1);
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_keys_do_not_displace_new_pixels_or_cross_chats() {
        let mut cache = Previews::default();
        cache.touch((1, 7));
        cache.touch((2, 7));
        cache.touch((1, 7));
        assert_eq!(cache.recent, [(1, 7), (2, 7)]);
        cache.trim(&mut BTreeMap::new(), Some(1));
        assert!(cache.recent.is_empty());
    }
}
