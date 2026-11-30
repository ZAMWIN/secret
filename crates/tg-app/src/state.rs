//! The immutable view kept by the UI and by worker tests.
//!
//! [`State::apply`] is the single place where a [`Delta`] changes data, which
//! makes deltas easy to unit-test without rendering a single pixel.

use std::collections::BTreeMap;

use crate::delta::{Delta, LoginStep, Profile, Settings, Status};
use crate::model::{Chat, ChatId, Folder, Message, MsgId, SearchHit};

/// Complete client state visible to the Iced shell.
#[derive(Debug, Clone)]
pub struct State {
    pub chats: Vec<Chat>,
    pub messages: BTreeMap<ChatId, Vec<Message>>,
    pub selected: Option<ChatId>,
    pub folders: Vec<Folder>,
    pub active_folder: i64,
    pub search: Vec<SearchHit>,
    pub query: String,
    pub draft: String,
    pub reply_to: Option<MsgId>,
    pub editing: Option<MsgId>,
    pub typing: Option<String>,
    pub presence: Option<String>,
    pub unread_total: u32,
    pub login: LoginStep,
    pub profile: Option<Profile>,
    pub settings: Settings,
    pub status: Status,
    pub loading: bool,
    pub emoji_open: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            login: LoginStep::Phone,
            status: Status::Online,
            settings: Settings::default(),
            active_folder: 0,
            chats: Vec::new(),
            messages: BTreeMap::new(),
            selected: None,
            folders: Vec::new(),
            search: Vec::new(),
            query: String::new(),
            draft: String::new(),
            reply_to: None,
            editing: None,
            typing: None,
            presence: None,
            unread_total: 0,
            profile: None,
            loading: false,
            emoji_open: false,
        }
    }
}

impl State {
    /// Create an empty state with the tdesktop-style defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply one incremental change.
    pub fn apply(&mut self, delta: Delta) {
        match delta {
            Delta::Chats(chats) => {
                self.chats = chats;
                Self::sort(&mut self.chats);
            }
            Delta::ChatUpsert(chat) => {
                if let Some(old) = self.chats.iter_mut().find(|c| c.id == chat.id) {
                    *old = chat;
                } else {
                    self.chats.push(chat);
                }
                Self::sort(&mut self.chats);
            }
            Delta::ChatRemoved(id) => self.chats.retain(|c| c.id != id),
            Delta::Messages {
                chat_id,
                messages,
                prepend,
            } => {
                let feed = self.messages.entry(chat_id).or_default();
                if prepend {
                    // Keep the existing copy when a page overlaps an edit/live update.
                    feed.extend(messages);
                    feed.sort_by_key(message_order);
                    feed.dedup_by_key(|message| message.id);
                } else {
                    let mut messages = messages;
                    messages.extend(feed.drain(..).filter(|message| message.id < 0));
                    messages.sort_by_key(message_order);
                    messages.dedup_by_key(|message| message.id);
                    *feed = messages;
                }
            }
            Delta::MessageUpsert(message) => {
                let feed = self.messages.entry(message.chat_id).or_default();
                if message.id > 0 && message.random_id != 0 {
                    feed.retain(|row| row.id > 0 || row.random_id != message.random_id);
                }
                if let Some(old) = feed.iter_mut().find(|m| m.id == message.id) {
                    *old = message;
                } else {
                    feed.push(message);
                }
                feed.sort_by_key(message_order);
            }
            Delta::MessagesRemoved { scope, ids } => {
                for (&chat, feed) in &mut self.messages {
                    if scope.matches(chat) {
                        feed.retain(|message| !ids.contains(&message.id));
                    }
                }
            }
            Delta::Selected(id) => self.selected = id,
            Delta::Folders(folders) => self.folders = folders,
            Delta::ActiveFolder(id) => self.active_folder = id,
            Delta::Search(hits) => self.search = hits,
            Delta::Query(query) => self.query = query,
            Delta::Draft(draft) => self.draft = draft,
            Delta::Reply(id) => self.reply_to = id,
            Delta::Editing(id) => self.editing = id,
            Delta::Typing(name) => self.typing = name,
            Delta::Presence(presence) => self.presence = presence,
            Delta::Unread(total) => self.unread_total = total,
            Delta::Login(step) => self.login = step,
            Delta::SignedOut => *self = Self::new(),
            Delta::Profile(profile) => self.profile = profile,
            Delta::Settings(settings) => self.settings = settings,
            Delta::Status(status) => self.status = status,
            Delta::Loading(loading) => self.loading = loading,
            Delta::EmojiToggle => self.emoji_open = !self.emoji_open,
            Delta::LoginError(_) | Delta::Toast(_) => {}
        }
    }

    /// Visible chats for the active folder, already sorted.
    pub fn visible_chats(&self) -> Vec<Chat> {
        self.visible_chat_rows().cloned().collect()
    }

    /// Borrow the matching rows so the sidebar can build just its viewport.
    pub fn visible_chat_rows(&self) -> impl Iterator<Item = &Chat> {
        let query = self.query.to_lowercase();
        self.chats
            .iter()
            .filter(|chat| match self.active_folder {
                1 => chat.archived,
                0 => !chat.archived,
                folder => chat.folders.contains(&folder) && !chat.archived,
            })
            .filter(move |chat| query.is_empty() || chat.title.to_lowercase().contains(&query))
    }

    /// Open messages for the selected chat.
    pub fn open_messages(&self) -> &[Message] {
        self.selected
            .and_then(|id| self.messages.get(&id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn sort(chats: &mut [Chat]) {
        chats.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.date.cmp(&a.date)));
    }
}

fn message_order(message: &Message) -> (bool, i64, MsgId) {
    if message.id < 0 {
        (true, message.date, message.id)
    } else {
        (false, 0, message.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChatKind, DeleteScope, Preview, SendState};

    fn chat(id: i64, date: i64, pinned: bool) -> Chat {
        Chat {
            id,
            title: format!("Chat {id}"),
            kind: ChatKind::Private,
            initials: "C".into(),
            color: 0,
            preview: Preview::Empty,
            date,
            unread: 0,
            pinned,
            muted: false,
            archived: false,
            online: false,
            draft: String::new(),
            folders: vec![0],
        }
    }

    fn message(id: i64, chat_id: i64, random_id: i64) -> Message {
        Message {
            id,
            chat_id,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0,
            text: "hi".into(),
            date: id,
            outgoing: true,
            state: SendState::Sending,
            reply: None,
            media: None,
            edited: false,
            random_id,
        }
    }

    #[test]
    fn pinned_sort_and_folder_filter() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![
            chat(1, 20, false),
            chat(2, 10, true),
            chat(3, 30, false),
        ]));
        assert_eq!(state.visible_chats()[0].id, 2);
        state.apply(Delta::ActiveFolder(1));
        assert!(state.visible_chats().is_empty());
    }

    #[test]
    fn optimistic_message_is_replaced_by_random_id() {
        let mut state = State::new();
        state.apply(Delta::MessageUpsert(message(-1, 5, 99)));
        state.apply(Delta::MessageUpsert(message(42, 5, 99)));
        assert_eq!(state.messages[&5].len(), 1);
        assert_eq!(state.messages[&5][0].id, 42);
    }

    #[test]
    fn prepend_deduplicates_and_upsert_edits() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(2, 1, 0)],
            prepend: false,
        });
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(2, 1, 0), message(1, 1, 0)],
            prepend: true,
        });
        assert_eq!(state.messages[&1].len(), 2);
        let mut edited = message(2, 1, 0);
        edited.text = "edited".into();
        state.apply(Delta::MessageUpsert(edited));
        assert_eq!(state.messages[&1][1].text, "edited");
    }

    #[test]
    fn failed_send_stays_at_the_bottom_after_a_history_refresh() {
        let mut state = State::new();
        let mut failed = message(-99, 1, 99);
        failed.state = SendState::Failed;
        state.apply(Delta::MessageUpsert(failed.clone()));
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(42, 1, 0)],
            prepend: false,
        });
        assert_eq!(state.messages[&1].last(), Some(&failed));
        state.apply(Delta::MessageUpsert(message(42, 1, 99)));
        assert_eq!(state.messages[&1].len(), 1);
    }

    #[test]
    fn older_pages_stay_in_chronological_order() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(3, 1, 0), message(4, 1, 0)],
            prepend: false,
        });
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(1, 1, 0), message(2, 1, 0), message(3, 1, 0)],
            prepend: true,
        });
        let ids: Vec<_> = state.messages[&1].iter().map(|row| row.id).collect();
        assert_eq!(ids, [1, 2, 3, 4]);
    }

    #[test]
    fn a_channel_delete_keeps_the_same_ids_in_other_chats_and_removes_the_whole_batch() {
        let channel = -1_000_000_000_001;
        let other_channel = -1_000_000_000_002;
        let mut state = State::new();
        for chat in [channel, other_channel, 10] {
            state.apply(Delta::Messages {
                chat_id: chat,
                messages: vec![message(42, chat, 0), message(43, chat, 0)],
                prepend: false,
            });
        }
        state.apply(Delta::MessagesRemoved {
            scope: DeleteScope::Chat(channel),
            ids: vec![42, 43],
        });
        assert!(state.messages[&channel].is_empty());
        assert_eq!(state.messages[&other_channel].len(), 2);
        assert_eq!(state.messages[&10].len(), 2);

        state.apply(Delta::MessagesRemoved {
            scope: DeleteScope::NonChannel,
            ids: vec![42],
        });
        assert_eq!(state.messages[&other_channel].len(), 2);
        assert_eq!(state.messages[&10][0].id, 43);
    }
}
