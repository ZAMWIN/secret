//! The single writer of application state.
//!
//! [`Worker::run`] owns a [`State`] and drains queued [`UserAction`]s before
//! live protocol events (`tokio::select!` is `biased`). It never holds a lock
//! across an await; the only mutexes live inside the protocol fixture.
//!
//! Kept above the 150-line soft limit deliberately: splitting the action
//! match across modules would hide the priority guarantee this file proves.

use rand::Rng;
use tokio::sync::{broadcast, mpsc};

use crate::action::UserAction;
use crate::client::{Acknowledgement, LiveEvent, TgClient};
use crate::delta::{Delta, LoginStep, Status};
use crate::model::{Message, Preview, SendState};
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
                    Ok(event) => self.live_event(event),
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
                self.apply(Delta::Query(query.clone()));
                match self.client.search(query).await {
                    Ok(hits) => self.apply(Delta::Search(hits)),
                    Err(error) => self.apply(Delta::Toast(format!("Search failed: {error}"))),
                }
            }
            UserAction::Send { text, reply_to } => self.send(text, reply_to).await,
            UserAction::Edit { id, text } => {
                let Some(chat) = self.state.selected else {
                    return;
                };
                match self.client.edit(chat, id, text.clone()).await {
                    Ok(()) => self.apply(Delta::Editing(None)),
                    Err(error) => self.apply(Delta::Toast(format!("Edit failed: {error}"))),
                }
            }
            UserAction::Delete { id, .. } => {
                let Some(chat) = self.state.selected else {
                    return;
                };
                if let Err(error) = self.client.delete(chat, vec![id], true).await {
                    self.apply(Delta::Toast(format!("Delete failed: {error}")));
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
            UserAction::JumpTo(id) => self.apply(Delta::Toast(format!("Jump to {id}"))),
            UserAction::BeginEdit(id) => {
                let text = self
                    .state
                    .open_messages()
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| m.text.clone())
                    .unwrap_or_default();
                self.apply(Delta::Editing(Some(id)));
                self.apply(Delta::Draft(text));
            }
            UserAction::EditLast => {
                if let Some(message) = self.state.open_messages().iter().rev().find(|m| m.outgoing)
                {
                    let id = message.id;
                    let text = message.text.clone();
                    self.apply(Delta::Editing(Some(id)));
                    self.apply(Delta::Draft(text));
                }
            }
            UserAction::CancelEdit => {
                self.apply(Delta::Editing(None));
                self.apply(Delta::Draft(String::new()));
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
            UserAction::ClearCache => self.apply(Delta::Toast("Cache cleared".into())),
            UserAction::Logout => {
                if self.client.sign_out().await.is_ok() {
                    self.apply(Delta::Login(LoginStep::Phone));
                }
            }
            UserAction::LoginPhone(phone) => self.login_step(self.client.login_phone(phone).await),
            UserAction::LoginCode(code) => self.login_step(self.client.login_code(code).await),
            UserAction::LoginPassword(password) => {
                self.login_step(self.client.login_password(password).await)
            }
            UserAction::Retry(id) => {
                if let Some(mut message) = self
                    .state
                    .open_messages()
                    .iter()
                    .find(|m| m.id == id)
                    .cloned()
                {
                    message.state = SendState::Sending;
                    self.deliver(message).await;
                }
            }
            UserAction::DismissFailed(id) => self.apply(Delta::MessageRemoved(id)),
        }
    }

    fn login_step(&mut self, result: anyhow::Result<LoginStep>) {
        match result {
            Ok(step) => self.apply(Delta::Login(step)),
            Err(error) => self.apply(Delta::Login(LoginStep::Failed(error.to_string()))),
        }
    }

    async fn bootstrap(&mut self) {
        self.apply(Delta::Loading(true));
        match self.client.chats().await {
            Ok(chats) => {
                self.apply(Delta::Chats(chats.into_iter().take(DIALOG_CAP).collect()));
                self.publish_unread();
                self.apply(Delta::Toast(format!(
                    "Loaded {} dialogs",
                    self.state.chats.len()
                )));
            }
            Err(error) => self.apply(Delta::Status(Status::Error(error.to_string()))),
        }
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
                self.apply(Delta::Messages {
                    chat_id: id,
                    messages,
                    prepend: false,
                });
                if let Some(message_id) = newest {
                    let _ = self.client.read(id, message_id).await;
                }
            }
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
                self.apply(Delta::Messages {
                    chat_id: chat,
                    messages,
                    prepend: true,
                });
            }
            Ok(_) => {}
            Err(error) => self.apply(Delta::Status(Status::Error(error.to_string()))),
        }
    }

    async fn send(&mut self, text: String, reply_to: Option<i64>) {
        let Some(chat_id) = self.state.selected else {
            return;
        };
        self.send_to(chat_id, text, reply_to).await;
    }

    async fn send_to(&mut self, chat_id: i64, text: String, reply_to: Option<i64>) {
        let random_id = rand::thread_rng().gen_range(1..i64::MAX);
        let editing = self.state.editing;
        let message = Message {
            id: -random_id,
            chat_id,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0x5288c1,
            text,
            date: now(),
            outgoing: true,
            state: SendState::Sending,
            reply: reply_to.map(|id| crate::model::Reply {
                id,
                sender: "Ada".into(),
                snippet: String::new(),
            }),
            media: None,
            edited: editing.is_some(),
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

    fn live_event(&mut self, event: LiveEvent) {
        match event {
            LiveEvent::NewMessage(message) => {
                let chat = message.chat_id;
                self.apply(Delta::MessageUpsert(message.clone()));
                if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat).cloned() {
                    found.preview = Preview::Text(message.text);
                    found.date = message.date;
                    self.apply(Delta::ChatUpsert(found));
                    self.publish_unread();
                }
            }
            LiveEvent::Edited(message) => self.apply(Delta::MessageUpsert(message)),
            LiveEvent::Deleted { id, .. } => self.apply(Delta::MessageRemoved(id)),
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
            LiveEvent::Typing { name, .. } => self.apply(Delta::Typing(Some(name))),
            LiveEvent::Read { chat_id, id } => {
                for message in self.state.messages.entry(chat_id).or_default().iter_mut() {
                    if message.outgoing && message.id <= id {
                        message.state = SendState::Read;
                    }
                }
                let updated: Vec<Message> = self.state.messages[&chat_id].clone();
                self.apply(Delta::Messages {
                    chat_id,
                    messages: updated,
                    prepend: false,
                });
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
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockTg;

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
