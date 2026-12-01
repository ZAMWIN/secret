//! The single writer of application state.
//!
//! [`Worker::run`] owns a [`State`] and drains queued [`UserAction`]s before
//! live protocol events (`tokio::select!` is `biased`). It never holds a lock
//! across an await; the only mutexes live inside the protocol fixture.
//!
//! Kept above the 150-line soft limit deliberately: splitting the action
//! match across modules would hide the priority guarantee this file proves.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rand::Rng;
use tokio::sync::{broadcast, mpsc};

use crate::action::UserAction;
use crate::client::{Acknowledgement, LiveEvent, TgClient};
use crate::delta::{Delta, LoginStep, Status};
use crate::model::{AvatarTarget, ChatKind, DeleteScope, Message, Preview, RasterImage, SendState};
use crate::state::State;

/// Maximum history rows held in memory for one chat.
pub const HISTORY_CAP: usize = 500;
/// Maximum dialogs held in memory.
pub const DIALOG_CAP: usize = 1_000;

/// Owns state; the only task allowed to mutate it.
pub struct Worker<C: TgClient> {
    client: C,
    state: State,
    actions: mpsc::UnboundedReceiver<UserAction>,
    live: broadcast::Receiver<LiveEvent>,
    out: mpsc::UnboundedSender<Delta>,
}

impl<C: TgClient> Worker<C> {
    /// Build a worker with its action inbox, live event stream and delta outbox.
    pub fn new(
        client: C,
        live: broadcast::Receiver<LiveEvent>,
        actions: mpsc::UnboundedReceiver<UserAction>,
        out: mpsc::UnboundedSender<Delta>,
    ) -> Self {
        Self {
            client,
            state: State::new(),
            actions,
            live,
            out,
        }
    }

    /// Run until both input channels close.
    pub async fn run(&mut self) {
        loop {
            tokio::select! {
                biased;
                action = self.actions.recv() => match action {
                    Some(action) => self.handle(action).await,
                    None => break,
                },
                event = self.live.recv() => match event {
                    Ok(event) => self.live_event(event).await,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                },
            }
        }
    }

    /// Apply a change locally and publish it to the UI.
    fn apply(&mut self, delta: Delta) {
        self.state.apply(delta.clone());
        let _ = self.out.send(delta);
    }

    /// Publish the inbox total used by the title and taskbar overlay.
    fn publish_unread(&mut self) {
        let total: u32 = self
            .state
            .chats
            .iter()
            .filter(|chat| !chat.archived)
            .map(|chat| chat.unread)
            .sum();
        self.apply(Delta::Unread(total));
    }

    async fn handle(&mut self, action: UserAction) {
        match action {
            UserAction::Bootstrap => self.bootstrap().await,
            UserAction::SelectChat(id) => self.select_chat(id).await,
            UserAction::SelectFolder(id) => self.apply(Delta::ActiveFolder(id)),
            UserAction::SetQuery(query) => {
                self.state.apply(Delta::Query(query.clone()));
                match self.client.search(query).await {
                    Ok(hits) => self.apply(Delta::Search(hits)),
                    Err(error) => self.apply(Delta::Toast(format!("Search failed: {error}"))),
                }
            }
            UserAction::Send {
                chat,
                text,
                reply_to,
            } => {
                self.send_to(chat, text, reply_to).await;
            }
            UserAction::Edit { chat, id, text } => {
                if self.state.selected != Some(chat)
                    || self.state.editing != Some(id)
                    || text.trim().is_empty()
                {
                    return;
                }
                match self.client.edit(chat, id, text.clone()).await {
                    Ok(()) => {
                        if let Some(mut message) = self
                            .state
                            .open_messages()
                            .iter()
                            .find(|row| row.id == id)
                            .cloned()
                        {
                            message.text = text;
                            message.edited = true;
                            self.apply(Delta::MessageUpsert(message));
                        }
                        self.apply(Delta::Editing(None));
                        self.state.apply(Delta::Draft(String::new()));
                    }
                    Err(error) => self.apply(Delta::Toast(format!("Edit failed: {error}"))),
                }
            }
            UserAction::Attach { chat, path } => match self.client.send_file(chat, path).await {
                Ok(message) => {
                    self.apply(Delta::MessageUpsert(message));
                    self.apply(Delta::Toast("Attachment sent".into()));
                }
                Err(error) => self.apply(Delta::Toast(format!("Attachment failed: {error}"))),
            },
            UserAction::Delete { chat, id, revoke } => {
                if id <= 0
                    || !self
                        .state
                        .messages
                        .get(&chat)
                        .is_some_and(|feed| feed.iter().any(|row| row.id == id))
                {
                    return;
                }
                match self.client.delete(chat, vec![id], revoke).await {
                    Ok(()) => self.apply(Delta::MessagesRemoved {
                        scope: DeleteScope::Chat(chat),
                        ids: vec![id],
                    }),
                    Err(error) => self.apply(Delta::Toast(format!("Delete failed: {error}"))),
                }
            }
            UserAction::Reply(id) => self.apply(Delta::Reply(Some(id))),
            UserAction::CancelReply => self.apply(Delta::Reply(None)),
            UserAction::Forward { ids, to } => {
                let Some(from) = self.state.selected else {
                    return;
                };
                let messages: Vec<Message> = self
                    .state
                    .messages
                    .get(&from)
                    .map(|feed| {
                        feed.iter()
                            .filter(|m| ids.contains(&m.id))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                for message in messages {
                    self.send_to(to, message.text.clone(), None).await;
                }
            }
            UserAction::Copy(_) => self.apply(Delta::Toast("Copied".into())),
            UserAction::Pin { chat, pin } => {
                if self.client.pin(chat, pin).await.is_ok() {
                    if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat).cloned()
                    {
                        found.pinned = pin;
                        self.apply(Delta::ChatUpsert(found));
                    }
                }
            }
            UserAction::Archive { chat, archive } => {
                if self.client.archive(chat, archive).await.is_ok() {
                    if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat).cloned()
                    {
                        found.archived = archive;
                        self.apply(Delta::ChatUpsert(found));
                    }
                }
            }
            UserAction::MarkRead { chat, id } => {
                let _ = self.client.read(chat, id).await;
            }
            UserAction::LoadOlder(chat) => self.load_older(chat).await,
            UserAction::RequestMedia { chat, message_ids } => {
                self.request_media(chat, message_ids).await;
            }
            UserAction::RequestFullPhoto { chat, message_id } => {
                if let Err(error) = self.client.request_full_photo(chat, message_id).await {
                    self.apply(Delta::FullPhotoFailed {
                        chat_id: chat,
                        message_id,
                        error: error.to_string(),
                    });
                }
            }
            UserAction::RequestAvatars(targets) => self.request_avatars(targets).await,
            UserAction::JumpTo { chat, id } => self.jump_to(chat, id).await,
            UserAction::BeginEdit { chat, id } => {
                if self.state.selected != Some(chat) {
                    return;
                }
                let text = self
                    .state
                    .open_messages()
                    .iter()
                    .find(|m| m.id == id && m.id > 0 && m.outgoing)
                    .map(|m| m.text.clone());
                let Some(text) = text else {
                    return;
                };
                self.apply(Delta::Editing(Some(id)));
                self.apply(Delta::Draft(text));
            }
            UserAction::EditLast => {
                if let Some(message) = self
                    .state
                    .open_messages()
                    .iter()
                    .rev()
                    .find(|m| m.outgoing && m.id > 0)
                {
                    let id = message.id;
                    let text = message.text.clone();
                    self.apply(Delta::Editing(Some(id)));
                    self.apply(Delta::Draft(text));
                }
            }
            UserAction::CancelEdit => {
                self.apply(Delta::Editing(None));
                self.state.apply(Delta::Draft(String::new()));
            }
            UserAction::ToggleEmoji => self.apply(Delta::EmojiToggle),
            UserAction::InsertEmoji(emoji) => {
                let mut draft = self.state.draft.clone();
                draft.push_str(&emoji);
                self.apply(Delta::Draft(draft));
            }
            UserAction::SetDraft(draft) => self.apply(Delta::Draft(draft)),
            UserAction::SetTyping => {
                if let Some(chat) = self.state.selected {
                    let _ = self.client.typing(chat).await;
                }
            }
            UserAction::OpenProfile(chat) => match self.client.profile(chat).await {
                Ok(profile) => self.apply(Delta::Profile(Some(profile))),
                Err(error) => self.apply(Delta::Toast(format!("Profile failed: {error}"))),
            },
            UserAction::CloseProfile => self.apply(Delta::Profile(None)),
            UserAction::OpenSettings | UserAction::CloseSettings => {
                self.apply(Delta::Toast("Settings".into()));
            }
            UserAction::SetFontPercent(percent) => {
                let mut settings = self.state.settings.clone();
                settings.font_percent = percent.clamp(80, 150);
                self.apply(Delta::Settings(settings));
            }
            UserAction::ClearCache => match self.client.clear_cache().await {
                Ok(count) => {
                    self.apply(Delta::CacheCleared);
                    self.apply(Delta::Toast(format!("Cache cleared: {count} files")));
                }
                Err(error) => self.apply(Delta::Toast(format!("Could not clear cache: {error}"))),
            },
            UserAction::Logout => match self.client.sign_out().await {
                Ok(()) => self.apply(Delta::SignedOut),
                Err(error) => self.apply(Delta::Toast(format!("Sign out failed: {error}"))),
            },
            UserAction::LoginPhone(phone) => {
                self.login_step(self.client.login_phone(phone).await).await
            }
            UserAction::LoginCode(code) => {
                self.login_step(self.client.login_code(code).await).await
            }
            UserAction::LoginPassword(password) => {
                self.login_step(self.client.login_password(password).await)
                    .await
            }
            UserAction::RestoreUnsent(messages) => {
                if self.state.login == LoginStep::LoggedIn {
                    for mut message in messages {
                        message.state = SendState::Failed;
                        self.apply(Delta::MessageUpsert(message));
                    }
                }
            }
            UserAction::Retry(id) => {
                if let Some(mut message) = self
                    .state
                    .open_messages()
                    .iter()
                    .find(|m| m.id == id && m.state == SendState::Failed)
                    .cloned()
                {
                    message.state = SendState::Sending;
                    self.deliver(message).await;
                }
            }
            UserAction::DismissFailed(id) => {
                if let Some(chat) = self.state.selected.filter(|_| {
                    self.state
                        .open_messages()
                        .iter()
                        .any(|row| row.id == id && row.state == SendState::Failed)
                }) {
                    self.apply(Delta::MessagesRemoved {
                        scope: DeleteScope::Chat(chat),
                        ids: vec![id],
                    });
                }
            }
        }
    }

    async fn login_step(&mut self, result: anyhow::Result<LoginStep>) {
        match result {
            Ok(LoginStep::LoggedIn) => self.bootstrap().await,
            Ok(step) => self.apply(Delta::Login(step)),
            Err(error) => self.apply(Delta::LoginError(format!("{error:#}"))),
        }
    }

    async fn bootstrap(&mut self) {
        self.apply(Delta::Loading(true));
        let chats = match self.client.chats().await {
            Ok(chats) => chats,
            Err(error) => {
                let reason = format!("Load dialogs: {error:#}");
                self.apply(Delta::Status(Status::Error(reason.clone())));
                self.apply(Delta::Login(LoginStep::Failed(reason)));
                self.apply(Delta::Loading(false));
                return;
            }
        };
        self.apply(Delta::Status(Status::Online));
        self.apply(Delta::Chats(chats.into_iter().take(DIALOG_CAP).collect()));
        self.publish_unread();
        if let Ok(folders) = self.client.folders().await {
            self.apply(Delta::Folders(folders));
        }
        let first = self.state.chats.first().map(|chat| chat.id);
        if let Some(id) = first {
            self.select_chat(id).await;
        }
        self.apply(Delta::Login(LoginStep::LoggedIn));
        self.apply(Delta::Loading(false));
    }

    async fn select_chat(&mut self, id: i64) {
        self.apply(Delta::Selected(Some(id)));
        self.apply(Delta::Typing(None));
        self.apply(Delta::Reply(None));
        self.apply(Delta::Editing(None));
        match self.client.history(id, i64::MAX, HISTORY_CAP).await {
            Ok(messages) => {
                let newest = messages.last().map(|message| message.id);
                let kind = self
                    .state
                    .chats
                    .iter()
                    .find(|chat| chat.id == id)
                    .map(|chat| chat.kind);
                let avatar_targets =
                    group_sender_avatar_targets(&messages, id, kind, &self.state.sender_avatars);
                self.apply(Delta::Messages {
                    chat_id: id,
                    messages,
                    prepend: false,
                });
                self.request_media(
                    id,
                    self.state
                        .messages
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .rev()
                        .filter(|message| {
                            message.id > 0
                                && message.media.is_some()
                                && message.media_path.is_none()
                        })
                        .take(32)
                        .map(|message| message.id)
                        .collect(),
                )
                .await;
                self.request_avatars(avatar_targets).await;
                if let Some(message_id) = newest {
                    let _ = self.client.read(id, message_id).await;
                    self.apply(Delta::ChatRead(id));
                    self.publish_unread();
                }
            }
            Err(error) => self.apply(Delta::Status(Status::Error(error.to_string()))),
        }
    }

    /// Open `chat` and page the history window so `id` is the newest row.
    async fn jump_to(&mut self, chat: i64, id: i64) {
        let loaded = self
            .state
            .messages
            .get(&chat)
            .is_some_and(|feed| feed.iter().any(|message| message.id == id));
        if self.state.selected != Some(chat) {
            self.apply(Delta::Selected(Some(chat)));
        }
        if id <= 0 || loaded {
            if self.state.messages.get(&chat).is_none_or(Vec::is_empty) {
                self.select_chat(chat).await;
            }
            return;
        }
        let offset = id.saturating_add(1);
        match self.client.history(chat, offset, HISTORY_CAP).await {
            Ok(messages) if !messages.is_empty() => {
                let media_ids = messages
                    .iter()
                    .rev()
                    .filter(|message| {
                        message.id > 0 && message.media.is_some() && message.media_path.is_none()
                    })
                    .take(32)
                    .map(|message| message.id)
                    .collect();
                let kind = self
                    .state
                    .chats
                    .iter()
                    .find(|row| row.id == chat)
                    .map(|row| row.kind);
                let avatar_targets =
                    group_sender_avatar_targets(&messages, chat, kind, &self.state.sender_avatars);
                self.apply(Delta::Messages {
                    chat_id: chat,
                    messages,
                    prepend: false,
                });
                self.request_media(chat, media_ids).await;
                self.request_avatars(avatar_targets).await;
            }
            Ok(_) => self.select_chat(chat).await,
            Err(error) => self.apply(Delta::Status(Status::Error(error.to_string()))),
        }
    }

    async fn load_older(&mut self, chat: i64) {
        let offset = self
            .state
            .messages
            .get(&chat)
            .and_then(|feed| feed.first())
            .map(|m| m.id)
            .unwrap_or(i64::MAX);
        match self.client.history(chat, offset, HISTORY_CAP).await {
            Ok(messages) if !messages.is_empty() => {
                let media_ids = messages
                    .iter()
                    .rev()
                    .filter(|message| {
                        message.id > 0 && message.media.is_some() && message.media_path.is_none()
                    })
                    .take(32)
                    .map(|message| message.id)
                    .collect();
                let kind = self
                    .state
                    .chats
                    .iter()
                    .find(|row| row.id == chat)
                    .map(|row| row.kind);
                let avatar_targets =
                    group_sender_avatar_targets(&messages, chat, kind, &self.state.sender_avatars);
                self.apply(Delta::Messages {
                    chat_id: chat,
                    messages,
                    prepend: true,
                });
                self.request_media(chat, media_ids).await;
                self.request_avatars(avatar_targets).await;
            }
            Ok(_) => {}
            Err(error) => self.apply(Delta::Status(Status::Error(error.to_string()))),
        }
    }

    async fn send_to(&mut self, chat_id: i64, text: String, reply_to: Option<i64>) {
        if text.trim().is_empty() {
            return;
        }
        let random_id = rand::thread_rng().gen_range(1..i64::MAX);
        let message = Message {
            id: -random_id,
            chat_id,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0x5288c1,
            text,
            rich_text: None,
            date: now(),
            outgoing: true,
            state: SendState::Sending,
            reply: reply_to.map(|id| {
                self.state
                    .messages
                    .get(&chat_id)
                    .and_then(|feed| feed.iter().find(|row| row.id == id))
                    .map(crate::model::Reply::from_message)
                    .unwrap_or_else(|| crate::model::Reply {
                        id,
                        sender: "Message".into(),
                        snippet: "Original message".into(),
                    })
            }),
            media: None,
            media_dimensions: None,
            media_path: None,
            edited: false,
            random_id,
        };
        self.deliver(message).await;
    }

    async fn deliver(&mut self, message: Message) {
        self.apply(Delta::MessageUpsert(message.clone()));
        match self.client.send(message.clone()).await {
            Ok(Acknowledgement { id, date }) => {
                let mut accepted = message;
                accepted.id = id;
                accepted.state = SendState::Sent;
                accepted.date = date;
                self.apply(Delta::MessageUpsert(accepted));
            }
            Err(error) => {
                let mut failed = message;
                failed.state = SendState::Failed;
                self.apply(Delta::MessageUpsert(failed));
                self.apply(Delta::Toast(format!("Send failed: {error}")));
            }
        }
    }

    async fn live_event(&mut self, event: LiveEvent) {
        match event {
            LiveEvent::Disconnected(error) => self.apply(Delta::Status(Status::Error(error))),
            LiveEvent::NewMessage(message) => {
                let mut message = message;
                resolve_reply(&self.state, &mut message);
                let chat = message.chat_id;
                let avatar_target = self
                    .state
                    .chats
                    .iter()
                    .find(|row| row.id == chat && row.kind == ChatKind::Group)
                    .filter(|_| !message.outgoing)
                    .map(|_| AvatarTarget::Sender(message.sender_id))
                    .filter(|target| match target {
                        AvatarTarget::Sender(id) => !self.state.sender_avatars.contains_key(id),
                        AvatarTarget::Chat(_) => false,
                    });
                self.apply(Delta::MessageUpsert(message.clone()));
                if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat).cloned() {
                    found.preview = Preview::Text(message.text);
                    found.date = message.date;
                    if self.state.selected != Some(chat) && !message.outgoing {
                        found.unread = found.unread.saturating_add(1);
                    }
                    self.apply(Delta::ChatUpsert(found));
                    self.publish_unread();
                }
                if self.state.selected == Some(chat) && !message.outgoing {
                    let _ = self.client.read(chat, message.id).await;
                    self.apply(Delta::ChatRead(chat));
                    self.publish_unread();
                }
                if let Some(target) = avatar_target {
                    self.request_avatars(vec![target]).await;
                }
            }
            LiveEvent::Edited(mut message) => {
                resolve_reply(&self.state, &mut message);
                self.apply(Delta::MessageUpsert(message));
            }
            LiveEvent::MediaReady {
                chat_id,
                message_id,
                path,
            } => {
                if let Some(mut message) = self
                    .state
                    .messages
                    .get(&chat_id)
                    .and_then(|feed| feed.iter().find(|row| row.id == message_id))
                    .cloned()
                {
                    message.media_path = Some(path);
                    self.apply(Delta::MessageUpsert(message));
                }
            }
            LiveEvent::FullPhotoReady {
                chat_id,
                message_id,
                image,
            } => self.apply(Delta::FullPhotoReady {
                chat_id,
                message_id,
                image,
            }),
            LiveEvent::FullPhotoFailed {
                chat_id,
                message_id,
                error,
            } => self.apply(Delta::FullPhotoFailed {
                chat_id,
                message_id,
                error,
            }),
            LiveEvent::AvatarReady { target, image } => {
                self.apply(Delta::AvatarReady { target, image });
            }
            LiveEvent::Deleted { scope, ids } => self.apply(Delta::MessagesRemoved { scope, ids }),
            LiveEvent::Acknowledged {
                random_id,
                id,
                date,
            } => {
                let found = self
                    .state
                    .messages
                    .values()
                    .flatten()
                    .find(|m| m.random_id == random_id)
                    .cloned();
                if let Some(mut message) = found {
                    message.id = id;
                    message.state = SendState::Sent;
                    message.date = date;
                    self.apply(Delta::MessageUpsert(message));
                }
            }
            LiveEvent::Typing { chat_id, name } => {
                if self.state.selected == Some(chat_id) && self.state.typing.as_ref() != Some(&name)
                {
                    self.apply(Delta::Typing(Some(name)));
                }
            }
            LiveEvent::Read { chat_id, id } => {
                let changed_messages = {
                    let Some(feed) = self.state.messages.get_mut(&chat_id) else {
                        return;
                    };
                    let mut changed = false;
                    for message in feed.iter_mut().filter(|row| {
                        row.outgoing && row.id > 0 && row.id <= id && row.state == SendState::Sent
                    }) {
                        message.state = SendState::Read;
                        changed = true;
                    }
                    changed.then(|| feed.clone())
                };
                if let Some(messages) = changed_messages {
                    self.apply(Delta::Messages {
                        chat_id,
                        messages,
                        prepend: false,
                    });
                }
            }
            LiveEvent::Presence { chat_id, online } => {
                if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat_id).cloned()
                {
                    found.online = online;
                    self.apply(Delta::ChatUpsert(found));
                }
            }
        }
    }

    async fn request_media(&mut self, chat: i64, message_ids: Vec<i64>) {
        if message_ids.is_empty() {
            return;
        }
        if let Err(error) = self.client.request_media(chat, message_ids).await {
            tracing::warn!(chat_id = chat, %error, "could not queue visible media");
            self.apply(Delta::Toast(format!("Media request failed: {error}")));
        }
    }

    async fn request_avatars(&self, targets: Vec<AvatarTarget>) {
        if targets.is_empty() {
            return;
        }
        if let Err(error) = self.client.request_avatars(targets).await {
            tracing::warn!(%error, "could not queue visible avatars");
        }
    }
}

fn resolve_reply(state: &State, message: &mut Message) {
    let Some(reply) = &mut message.reply else {
        return;
    };
    if let Some(target) = state
        .messages
        .get(&message.chat_id)
        .and_then(|feed| feed.iter().find(|row| row.id == reply.id))
    {
        *reply = crate::model::Reply::from_message(target);
    }
}

fn group_sender_avatar_targets(
    messages: &[Message],
    chat_id: i64,
    chat_kind: Option<ChatKind>,
    cached: &HashMap<i64, Arc<RasterImage>>,
) -> Vec<AvatarTarget> {
    if chat_kind != Some(ChatKind::Group) {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    messages
        .iter()
        .rev()
        .filter(|message| !message.outgoing && message.sender_id != chat_id)
        .filter(|message| !cached.contains_key(&message.sender_id))
        .filter_map(|message| {
            seen.insert(message.sender_id)
                .then_some(AvatarTarget::Sender(message.sender_id))
        })
        .take(32)
        .collect()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockTg;

    #[tokio::test]
    async fn incoming_message_increments_unread_only_in_a_different_chat() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        worker.state.apply(Delta::Chats(vec![crate::model::Chat {
            id: 10,
            title: "Ada".into(),
            kind: crate::model::ChatKind::Private,
            is_contact: false,
            is_bot: false,
            initials: "A".into(),
            color: 0x5288c1,
            avatar: None,
            preview: Preview::Text(String::new()),
            date: 0,
            unread: 0,
            pinned: false,
            muted: false,
            archived: false,
            unread_mark: false,
            online: false,
            draft: String::new(),
            folders: vec![0],
        }]));
        worker.state.apply(Delta::Selected(Some(11)));
        worker
            .live_event(LiveEvent::NewMessage(Message {
                id: 1,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0x5288c1,
                text: "hello".into(),
                rich_text: None,
                date: 1,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_dimensions: None,
                media_path: None,
                edited: false,
                random_id: 0,
            }))
            .await;
        assert_eq!(worker.state.chats[0].unread, 1);
        assert_eq!(worker.state.unread_total, 1);
    }

    #[tokio::test]
    async fn incoming_message_in_the_open_chat_clears_the_badge() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let row = crate::model::Chat {
            id: 10,
            title: "Ada".into(),
            kind: crate::model::ChatKind::Private,
            is_contact: false,
            is_bot: false,
            initials: "A".into(),
            color: 0x5288c1,
            avatar: None,
            preview: Preview::Text(String::new()),
            date: 0,
            unread: 3,
            pinned: false,
            muted: false,
            archived: false,
            unread_mark: true,
            online: false,
            draft: String::new(),
            folders: vec![0],
        };
        worker.state.apply(Delta::Chats(vec![row]));
        worker.state.apply(Delta::Selected(Some(10)));
        worker
            .live_event(LiveEvent::NewMessage(Message {
                id: 1,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0x5288c1,
                text: "hello".into(),
                rich_text: None,
                date: 1,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_dimensions: None,
                media_path: None,
                edited: false,
                random_id: 0,
            }))
            .await;
        assert_eq!(worker.state.chats[0].unread, 0);
        assert!(!worker.state.chats[0].unread_mark);
        assert_eq!(worker.state.unread_total, 0);
    }

    #[tokio::test]
    async fn clearing_the_cache_emits_a_delta_and_forgets_media_paths() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let mut row = message(1, 10, 2, false);
        row.media = Some(crate::model::MediaKind::Photo);
        row.media_path = Some(std::path::PathBuf::from("media/1.jpg"));
        worker.state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![row],
            prepend: false,
        });

        worker.handle(UserAction::ClearCache).await;

        assert!(worker.state.messages[&10][0].media_path.is_none());
        let mut saw_cleared = false;
        while let Ok(delta) = delta_rx.try_recv() {
            saw_cleared |= delta == Delta::CacheCleared;
        }
        assert!(saw_cleared);
    }

    #[tokio::test]
    async fn attaching_a_file_publishes_the_sent_message() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        worker.state.apply(Delta::Selected(Some(10)));

        worker
            .handle(UserAction::Attach {
                chat: 10,
                path: std::path::PathBuf::from("photo.jpg"),
            })
            .await;

        let feed = worker.state.messages.get(&10).expect("sent attachment");
        assert_eq!(feed.len(), 1);
        assert_eq!(feed[0].media, Some(crate::model::MediaKind::Photo));
        assert_eq!(feed[0].text, "photo.jpg");
        assert!(feed[0].outgoing);
    }

    #[tokio::test]
    async fn jumping_to_a_message_loads_the_page_ending_at_it() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);

        worker.handle(UserAction::JumpTo { chat: 10, id: 5 }).await;

        assert_eq!(worker.state.selected, Some(10));
        let feed = worker.state.messages.get(&10).expect("jumped page");
        assert_eq!(feed.last().map(|message| message.id), Some(5));
        assert!(feed.iter().all(|message| message.id <= 5));
    }

    #[test]
    fn group_sender_avatar_requests_are_unique_and_skip_cached_senders() {
        let messages = vec![
            message(1, -100, 2, false),
            message(2, -100, 2, false),
            message(3, -100, 3, false),
        ];
        let targets =
            group_sender_avatar_targets(&messages, -100, Some(ChatKind::Group), &HashMap::new());

        assert_eq!(
            targets,
            vec![AvatarTarget::Sender(3), AvatarTarget::Sender(2)]
        );
        let cached = HashMap::from([(
            2,
            Arc::new(RasterImage {
                width: 1,
                height: 1,
                rgba: Arc::from([1_u8, 2, 3, 4]),
            }),
        )]);
        assert_eq!(
            group_sender_avatar_targets(&messages, -100, Some(ChatKind::Group), &cached),
            vec![AvatarTarget::Sender(3)]
        );
        assert!(group_sender_avatar_targets(
            &messages,
            -100,
            Some(ChatKind::Private),
            &HashMap::new()
        )
        .is_empty());
    }

    fn message(id: i64, chat_id: i64, sender_id: i64, outgoing: bool) -> Message {
        Message {
            id,
            chat_id,
            sender_id,
            sender_name: format!("Sender {sender_id}"),
            sender_color: 0,
            text: String::new(),
            rich_text: None,
            date: id,
            outgoing,
            state: SendState::Sent,
            reply: None,
            media: None,
            media_dimensions: None,
            media_path: None,
            edited: false,
            random_id: 0,
        }
    }

    fn fixture() -> (
        MockTg,
        mpsc::UnboundedSender<UserAction>,
        mpsc::UnboundedReceiver<Delta>,
    ) {
        let mock = MockTg::new();
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        tokio::spawn(async move { worker.run().await });
        (mock, action_tx, delta_rx)
    }

    #[tokio::test]
    async fn ui_actions_are_applied_before_live_events() {
        let mock = MockTg::new();
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        // Queue both sources before the worker starts, so the biased select
        // alone decides the order.
        mock.incoming(10, "live");
        action_tx
            .send(UserAction::ToggleEmoji)
            .expect("action queued");
        tokio::spawn(async move { worker.run().await });
        let first = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
            .await
            .expect("delta arrived")
            .expect("delta");
        assert_eq!(first, Delta::EmojiToggle);
    }

    #[tokio::test]
    async fn failed_dialog_bootstrap_offers_connection_retry() {
        let mock = MockTg::new();
        mock.fail_dialogs();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        assert!(matches!(worker.state.login, LoginStep::Failed(_)));
        assert!(matches!(worker.state.status, Status::Error(_)));
        assert!(!worker.state.loading);
    }

    #[tokio::test]
    async fn sign_in_failure_keeps_the_step_and_success_loads_the_dialogs() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker
            .handle(UserAction::LoginPhone("fixture".into()))
            .await;
        worker.handle(UserAction::LoginCode(String::new())).await;
        assert!(matches!(worker.state.login, LoginStep::Code { .. }));
        assert!(matches!(
            deltas.try_recv(),
            Ok(Delta::Login(LoginStep::Code { .. }))
        ));
        assert!(matches!(deltas.try_recv(), Ok(Delta::LoginError(_))));
        worker.handle(UserAction::LoginCode("fixture".into())).await;
        worker
            .handle(UserAction::LoginPassword("fixture".into()))
            .await;
        assert_eq!(worker.state.login, LoginStep::LoggedIn);
        assert!(!worker.state.chats.is_empty());
    }

    #[tokio::test]
    async fn failed_send_retries_then_edits_and_deletes_the_same_message() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        mock.set_flood(true);
        worker
            .handle(UserAction::Send {
                chat: 10,
                text: "original".into(),
                reply_to: None,
            })
            .await;
        let failed = worker
            .state
            .open_messages()
            .last()
            .expect("failed row")
            .clone();
        assert_eq!(failed.state, SendState::Failed);
        mock.set_flood(false);
        // Reconnect replaces the worker; the UI hands back its unsent rows.
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        worker
            .handle(UserAction::RestoreUnsent(vec![failed.clone()]))
            .await;
        worker.handle(UserAction::SelectChat(10)).await;
        worker.handle(UserAction::Retry(failed.id)).await;
        let sent = worker.state.open_messages().last().expect("accepted row");
        let id = sent.id;
        assert!(id > 0);
        assert_eq!(sent.random_id, failed.random_id);
        worker.handle(UserAction::SelectChat(10)).await;
        worker.handle(UserAction::BeginEdit { chat: 10, id }).await;
        worker
            .handle(UserAction::Edit {
                chat: 10,
                id,
                text: "edited".into(),
            })
            .await;
        assert_eq!(
            worker
                .state
                .open_messages()
                .last()
                .expect("edited row")
                .text,
            "edited"
        );
        worker.handle(UserAction::SelectChat(11)).await;
        worker
            .handle(UserAction::Delete {
                chat: 10,
                id,
                revoke: true,
            })
            .await;
        assert!(mock
            .history(10, i64::MAX, HISTORY_CAP)
            .await
            .expect("history")
            .iter()
            .all(|message| message.id != id));
        assert_eq!(worker.state.selected, Some(11));
    }

    #[tokio::test]
    async fn optimistic_send_is_acknowledged() {
        let (_mock, actions, mut deltas) = fixture();
        actions.send(UserAction::SelectChat(10)).expect("queued");
        for _ in 0..8 {
            let delta = tokio::time::timeout(std::time::Duration::from_secs(2), deltas.recv())
                .await
                .expect("history delta")
                .expect("open");
            if matches!(delta, Delta::Messages { .. }) {
                break;
            }
        }
        actions
            .send(UserAction::Send {
                chat: 10,
                text: "hi".into(),
                reply_to: None,
            })
            .expect("queued");
        let mut saw_sending = false;
        let mut acknowledged = false;
        for _ in 0..8 {
            let delta = tokio::time::timeout(std::time::Duration::from_secs(2), deltas.recv())
                .await
                .expect("delta")
                .expect("open");
            if let Delta::MessageUpsert(message) = delta {
                if message.state == SendState::Sending {
                    saw_sending = true;
                }
                if message.state == SendState::Sent {
                    assert!(message.id > 0);
                    acknowledged = true;
                    break;
                }
            }
        }
        assert!(saw_sending && acknowledged);
    }
}
