//! In-process protocol fixture. No network, no session file, no credentials.
//!
//! `MockTg` owns a deterministic copy of chats and history, answers every
//! [`crate::client::TgClient`] call, and publishes live events on a broadcast
//! channel so tests can drive updates without a Telegram account.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;
#[cfg(test)]
use tokio::sync::{mpsc, Semaphore};

use crate::client::{Acknowledgement, LiveEvent, TgClient};
use crate::delta::{LoginStep, Profile};
use crate::model::{
    Chat, ChatId, ChatKind, DeleteScope, Folder, MediaKind, Message, MsgId, Preview, SearchHit,
    SendState,
};

/// Mutable fixture state behind a short-lived lock.
struct MockData {
    proxies: Vec<crate::model::ProxyInfo>,
    next_proxy: i32,
    chats: Vec<Chat>,
    messages: BTreeMap<ChatId, Vec<Message>>,
    next_id: i64,
    flood: bool,
    #[cfg(test)]
    fail_dialogs: bool,
    #[cfg(test)]
    during_dialogs: Vec<LiveEvent>,
    #[cfg(test)]
    fail_reads: bool,
    #[cfg(test)]
    fail_next_read: bool,
    #[cfg(test)]
    fail_406: bool,
    #[cfg(test)]
    fail_td_406: bool,
    #[cfg(test)]
    fail_reacts: bool,
    #[cfg(test)]
    fail_uploads: bool,
    #[cfg(test)]
    upload_gate: Option<Arc<Semaphore>>,
    #[cfg(test)]
    upload_started: Option<mpsc::UnboundedSender<()>>,
    #[cfg(test)]
    send_gate: Option<Arc<Semaphore>>,
    #[cfg(test)]
    send_started: Option<mpsc::UnboundedSender<()>>,
    #[cfg(test)]
    media_gate: Option<Arc<Semaphore>>,
    #[cfg(test)]
    media_started: Option<mpsc::UnboundedSender<()>>,
    #[cfg(test)]
    media_requests: Vec<(ChatId, Vec<MsgId>)>,
    #[cfg(test)]
    optimize_calls: Vec<crate::persist::StorageLimit>,
    #[cfg(test)]
    fail_optimize: bool,
    #[cfg(test)]
    file_bytes: Option<i64>,
}

/// Deterministic Telegram stand-in used by every app-layer test.
#[derive(Clone)]
pub struct MockTg {
    data: Arc<Mutex<MockData>>,
    live: broadcast::Sender<LiveEvent>,
}

impl MockTg {
    /// Build the standard fixture: all chat kinds, folders and previews.
    #[must_use]
    pub fn new() -> Self {
        let (live, _) = broadcast::channel(512);
        let chats = fixture_chats();
        let mut messages = BTreeMap::new();
        let mut private = fixture_history(10);
        if let Some(row) = private.iter_mut().find(|row| row.id == 6) {
            row.text.clear();
            row.media = Some(MediaKind::Sticker);
            row.detail = Some(Arc::new(crate::model::MessageDetail::Sticker {
                emoji: "🐱".into(),
                preview: crate::model::StickerPreview::Missing,
            }));
        }
        messages.insert(10, private);
        messages.insert(11, team_history());
        Self {
            data: Arc::new(Mutex::new(MockData {
                proxies: Vec::new(),
                next_proxy: 1,
                chats,
                messages,
                next_id: 1_000,
                flood: false,
                #[cfg(test)]
                fail_dialogs: false,
                #[cfg(test)]
                during_dialogs: Vec::new(),
                #[cfg(test)]
                fail_reads: false,
                #[cfg(test)]
                fail_next_read: false,
                #[cfg(test)]
                fail_406: false,
                #[cfg(test)]
                fail_td_406: false,
                #[cfg(test)]
                fail_reacts: false,
                #[cfg(test)]
                fail_uploads: false,
                #[cfg(test)]
                upload_gate: None,
                #[cfg(test)]
                upload_started: None,
                #[cfg(test)]
                send_gate: None,
                #[cfg(test)]
                send_started: None,
                #[cfg(test)]
                media_gate: None,
                #[cfg(test)]
                media_started: None,
                #[cfg(test)]
                media_requests: Vec::new(),
                #[cfg(test)]
                optimize_calls: Vec::new(),
                #[cfg(test)]
                fail_optimize: false,
                #[cfg(test)]
                file_bytes: Some(0),
            })),
            live,
        }
    }

    /// Subscribe to simulated updates before driving the worker.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    /// Inject a live event (used by tests and the `--mock` smoke workload).
    pub fn emit(&self, event: LiveEvent) {
        let _ = self.live.send(event);
    }

    /// Force subsequent sends to fail with a simulated `FLOOD_WAIT`.
    pub fn set_flood(&self, flood: bool) {
        if let Ok(mut data) = self.data.lock() {
            data.flood = flood;
        }
    }

    #[cfg(test)]
    pub(crate) fn emit_during_dialogs(&self, events: Vec<LiveEvent>) {
        self.lock().during_dialogs = events;
    }

    #[cfg(test)]
    pub(crate) fn fail_dialogs(&self) {
        self.lock().fail_dialogs = true;
    }

    #[cfg(test)]
    pub(crate) fn fail_uploads(&self) {
        self.lock().fail_uploads = true;
    }

    #[cfg(test)]
    pub(crate) fn fail_reads(&self) {
        self.lock().fail_reads = true;
    }

    /// Fail only the next read call; used to exercise the worker's one retry.
    #[cfg(test)]
    pub(crate) fn fail_next_read(&self) {
        self.lock().fail_next_read = true;
    }

    /// Force chats/login/full-photo calls to fail with a typed RPC 406,
    /// the code Telegram reserves for failures hidden from the user.
    #[cfg(test)]
    pub(crate) fn fail_with_406(&self) {
        self.lock().fail_406 = true;
    }

    /// Force chats/login/full-photo calls to fail with a typed `TDLib` 406.
    #[cfg(test)]
    pub(crate) fn fail_with_td_406(&self) {
        self.lock().fail_td_406 = true;
    }

    #[cfg(test)]
    pub(crate) fn fail_reacts(&self) {
        self.lock().fail_reacts = true;
    }

    #[cfg(test)]
    pub(crate) fn hold_uploads(&self) -> (Arc<Semaphore>, mpsc::UnboundedReceiver<()>) {
        let gate = Arc::new(Semaphore::new(0));
        let (started_tx, started_rx) = mpsc::unbounded_channel();
        let mut data = self.lock();
        data.upload_gate = Some(Arc::clone(&gate));
        data.upload_started = Some(started_tx);
        (gate, started_rx)
    }

    #[cfg(test)]
    pub(crate) fn replace_history(&self, chat: ChatId, rows: Vec<Message>) {
        self.lock().messages.insert(chat, rows);
    }

    #[cfg(test)]
    pub(crate) fn hold_sends(&self) -> (Arc<Semaphore>, mpsc::UnboundedReceiver<()>) {
        let gate = Arc::new(Semaphore::new(0));
        let (started_tx, started_rx) = mpsc::unbounded_channel();
        let mut data = self.lock();
        data.send_gate = Some(Arc::clone(&gate));
        data.send_started = Some(started_tx);
        (gate, started_rx)
    }

    #[cfg(test)]
    pub(crate) fn hold_media(&self) -> (Arc<Semaphore>, mpsc::UnboundedReceiver<()>) {
        let gate = Arc::new(Semaphore::new(0));
        let (started_tx, started_rx) = mpsc::unbounded_channel();
        let mut data = self.lock();
        data.media_gate = Some(Arc::clone(&gate));
        data.media_started = Some(started_tx);
        (gate, started_rx)
    }

    #[cfg(test)]
    pub(crate) fn media_requests(&self) -> Vec<(ChatId, Vec<MsgId>)> {
        self.lock().media_requests.clone()
    }

    #[cfg(test)]
    pub(crate) fn set_file_bytes(&self, bytes: Option<i64>) {
        self.lock().file_bytes = bytes;
    }

    #[cfg(test)]
    pub(crate) fn fail_optimize(&self) {
        self.lock().fail_optimize = true;
    }

    #[cfg(test)]
    pub(crate) fn optimize_calls(&self) -> Vec<crate::persist::StorageLimit> {
        self.lock().optimize_calls.clone()
    }

    /// Simulate an incoming message from another user.
    #[must_use]
    pub fn incoming(&self, chat_id: ChatId, text: &str) -> MsgId {
        let id = {
            let mut data = self.lock();
            let id = data.next_id;
            data.next_id = data.next_id.saturating_add(1);
            data.messages.entry(chat_id).or_default().push(Message {
                id,
                chat_id,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0x52_88_c1,
                text: text.into(),
                rich_text: None,
                detail: None,
                date: chrono::Utc::now().timestamp(),
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_dimensions: None,
                media_path: None,
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                media_duration: 0,
                author_signature: String::new(),
                reactions: Vec::new(),
            });
            id
        };
        let message = self.find(chat_id, id);
        self.emit(LiveEvent::NewMessage(message));
        id
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MockData> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn find(&self, chat_id: ChatId, id: MsgId) -> Message {
        self.lock()
            .messages
            .get(&chat_id)
            .and_then(|feed| feed.iter().find(|m| m.id == id))
            .cloned()
            .unwrap_or_else(|| Message {
                id,
                chat_id,
                sender_id: 0,
                sender_name: String::new(),
                sender_color: 0,
                text: String::new(),
                rich_text: None,
                detail: None,
                date: 0,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_dimensions: None,
                media_path: None,
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                media_duration: 0,
                author_signature: String::new(),
                reactions: Vec::new(),
            })
    }
}

impl Default for MockTg {
    fn default() -> Self {
        Self::new()
    }
}

fn fixture_chats() -> Vec<Chat> {
    let now = chrono::Utc::now().timestamp();
    vec![
        chat(
            10,
            "Ada Lovelace",
            ChatKind::Private,
            Preview::Text("See you tomorrow".into()),
            now - 3_600,
            0,
            false,
            false,
        ),
        chat(
            11,
            "Design Team",
            ChatKind::Group,
            Preview::Sender {
                name: "Grace".into(),
                color: 0xe1_70_5e,
                text: "mockups are ready".into(),
            },
            now - 7_200,
            2,
            true,
            false,
        ),
        chat(
            12,
            "Photo Club",
            ChatKind::Group,
            Preview::Media {
                kind: MediaKind::Photo,
                caption: String::new(),
            },
            now - 90_000,
            0,
            false,
            true,
        ),
        chat(
            13,
            "News",
            ChatKind::Channel,
            Preview::Text("Weekly digest".into()),
            now - 200_000,
            5,
            false,
            false,
        ),
        chat(
            14,
            "Mock Me",
            ChatKind::Private,
            Preview::Text("Remember this".into()),
            now - 300_000,
            0,
            false,
            false,
        ),
        chat(
            15,
            "Old Group",
            ChatKind::Group,
            Preview::Text("archived chat".into()),
            now - 8 * 86_400,
            0,
            false,
            false,
        ),
    ]
}

// The fixture builder deliberately takes every distinguishable chat property.
#[allow(clippy::too_many_arguments)]
fn chat(
    id: ChatId,
    title: &str,
    kind: ChatKind,
    preview: Preview,
    date: i64,
    unread: u32,
    pinned: bool,
    muted: bool,
) -> Chat {
    Chat {
        id,
        title: title.into(),
        kind,
        private_user_id: (kind == ChatKind::Private).then_some(id),
        is_contact: false,
        is_bot: false,
        initials: crate::model::initials(title),
        color: crate::model::sender_color(id),
        avatar: None,
        preview,
        preview_outgoing: false,
        preview_read: false,
        verified: false,
        date,
        unread,
        pinned,
        order: 0,
        muted,
        archived: id == 15,
        unread_mark: false,
        online: id == 10,
        draft: String::new(),
        folders: if id == 12 { vec![0, 2] } else { vec![0] },
        server_folders: Vec::new(),
        has_photo: true,
    }
}

fn team_history() -> Vec<Message> {
    use crate::model::{ChecklistItem, MessageDetail as Detail, Poll, PollOption};
    let mut rows = fixture_history(11);
    for (row, (label, detail)) in rows.iter_mut().skip(4).zip([
        ("Group created: Design Team", Detail::Service),
        (
            "Poll: Which design should we try?",
            Detail::Poll(Poll {
                options: ["Light", "Dark", "High contrast"]
                    .into_iter()
                    .map(|text| PollOption {
                        text: text.into(),
                        chosen: false,
                        percent: None,
                        voters: None,
                    })
                    .collect(),
                voters: 0,
                anonymous: true,
                multiple: true,
                closed: false,
                pending: false,
                quiz: false,
                correct: None,
                explanation: String::new(),
            }),
        ),
        (
            "Checklist: Review",
            Detail::Checklist {
                editable: true,
                tasks: vec![
                    ChecklistItem {
                        id: 7,
                        text: "Prepare mockups".into(),
                        done: true,
                    },
                    ChecklistItem {
                        id: 42,
                        text: "Review colours".into(),
                        done: false,
                    },
                ],
            },
        ),
        (
            "https://telegram.org",
            Detail::Link {
                site: "Telegram".into(),
                title: "Telegram Messenger".into(),
                description: "Messaging on mobile and desktop.".into(),
                url: "https://telegram.org".into(),
                above: false,
            },
        ),
    ]) {
        row.text = label.into();
        row.detail = Some(Arc::new(detail));
    }
    rows
}

fn fixture_history(chat_id: ChatId) -> Vec<Message> {
    let now = chrono::Utc::now().timestamp();
    (1..=8)
        .map(|id| Message {
            id,
            chat_id,
            sender_id: if id % 3 == 0 { 2 } else { 1 },
            sender_name: if id % 3 == 0 {
                "Ada".into()
            } else {
                "Me".into()
            },
            sender_color: 0x6a_b3_f3,
            text: format!("message {id}"),
            rich_text: None,
            detail: None,
            date: now - (8 - id) * 600,
            outgoing: id % 3 != 0,
            state: SendState::Read,
            reply: None,
            media: if id == 4 {
                Some(MediaKind::Photo)
            } else {
                None
            },
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            random_id: 0,
            views: 0,
            media_duration: 0,
            author_signature: if chat_id == 13 {
                "Newsroom".into()
            } else {
                String::new()
            },
            reactions: Vec::new(),
        })
        .collect()
}

/// Typed RPC 406 the way the grammers adapter surfaces it.
#[cfg(test)]
fn rpc_406() -> anyhow::Error {
    anyhow::Error::new(grammers_client::InvocationError::Rpc(
        grammers_client::sender::RpcError {
            code: 406,
            name: "FIXTURE_NOT_MODIFIED".into(),
            value: None,
            caused_by: None,
        },
    ))
}

/// Typed `TDLib` 406 the way the td-core adapter surfaces it.
#[cfg(test)]
fn td_406() -> anyhow::Error {
    anyhow::Error::new(td_core::TdError {
        code: 406,
        message: "fixture td 406".into(),
    })
}

impl TgClient for MockTg {
    async fn prefer_ipv6(&self, _enabled: bool) -> anyhow::Result<()> {
        Ok(())
    }
    async fn use_system_proxy(&self) -> anyhow::Result<()> {
        self.add_proxy(crate::model::ProxySpec {
            kind: crate::model::ProxySpecKind::Http,
            host: "system.example".into(),
            port: 8080,
            username: String::new(),
            password: String::new(),
            secret: String::new(),
        })
        .await
        .map(|_| ())
    }
    async fn proxies(&self) -> anyhow::Result<Vec<crate::model::ProxyInfo>> {
        Ok(self.lock().proxies.clone())
    }

    async fn ping_proxy(&self, id: i32) -> anyhow::Result<std::time::Duration> {
        anyhow::ensure!(
            self.lock()
                .proxies
                .iter()
                .any(|p| p.id == id && p.host != "offline.invalid"),
            "unavailable"
        );
        Ok(std::time::Duration::from_millis(42))
    }

    async fn add_proxy(&self, spec: crate::model::ProxySpec) -> anyhow::Result<i32> {
        let mut data = self.lock();
        let id = data.next_proxy;
        data.next_proxy += 1;
        for p in &mut data.proxies {
            p.enabled = false;
        }
        data.proxies.push(crate::model::ProxyInfo {
            id,
            kind: spec.kind.label().into(),
            host: spec.host,
            port: spec.port,
            enabled: true,
            check: crate::model::ProxyCheck::Checking,
        });
        Ok(id)
    }

    async fn edit_proxy(
        &self,
        id: i32,
        spec: crate::model::ProxySpec,
        keep_auth: bool,
    ) -> anyhow::Result<()> {
        let mut data = self.lock();
        let p = data
            .proxies
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| anyhow::anyhow!("unknown proxy"))?;
        anyhow::ensure!(
            !keep_auth || p.kind == spec.kind.label(),
            "proxy type changed"
        );
        p.host = spec.host;
        p.port = spec.port;
        p.kind = spec.kind.label().into();
        Ok(())
    }

    async fn set_proxy_enabled(&self, id: i32, enabled: bool) -> anyhow::Result<()> {
        let mut data = self.lock();
        anyhow::ensure!(data.proxies.iter().any(|p| p.id == id), "unknown proxy");
        for proxy in &mut data.proxies {
            proxy.enabled = enabled && proxy.id == id;
        }
        Ok(())
    }

    async fn disable_proxies(&self) -> anyhow::Result<()> {
        for proxy in &mut self.lock().proxies {
            proxy.enabled = false;
        }
        Ok(())
    }

    async fn remove_proxy(&self, id: i32) -> anyhow::Result<()> {
        self.lock().proxies.retain(|p| p.id != id);
        Ok(())
    }

    async fn chats(&self) -> anyhow::Result<Vec<Chat>> {
        #[cfg(test)]
        {
            let events = std::mem::take(&mut self.lock().during_dialogs);
            for event in events {
                self.emit(event);
            }
        }
        let data = self.lock();
        #[cfg(test)]
        if data.fail_406 {
            return Err(rpc_406());
        }
        #[cfg(test)]
        if data.fail_td_406 {
            return Err(td_406());
        }
        #[cfg(test)]
        anyhow::ensure!(!data.fail_dialogs, "fixture dialog request failed");
        Ok(data.chats.clone())
    }

    async fn me(&self) -> anyhow::Result<Option<crate::delta::Me>> {
        Ok(Some(crate::delta::Me {
            user_id: 14,
            name: "Mock Me".into(),
            username: "mockme".into(),
            phone: "+10000000000".into(),
            initials: "MM".into(),
        }))
    }

    async fn folders(&self) -> anyhow::Result<Vec<Folder>> {
        Ok(vec![
            Folder {
                id: 0,
                title: "All Chats".into(),
                icon: "chats".into(),
                unread: 7,
                archived: false,
                ..Folder::default()
            },
            Folder {
                id: 1,
                title: "Archived".into(),
                icon: "archive".into(),
                unread: 0,
                archived: true,
                ..Folder::default()
            },
            Folder {
                id: 2,
                title: "Work".into(),
                icon: "folder".into(),
                unread: 0,
                archived: false,
                include_peers: vec![12],
                ..Folder::default()
            },
        ])
    }

    async fn history(
        &self,
        chat_id: ChatId,
        offset_id: MsgId,
        limit: usize,
    ) -> anyhow::Result<Vec<Message>> {
        Ok(self
            .lock()
            .messages
            .get(&chat_id)
            .map(|feed| {
                let mut page: Vec<Message> =
                    feed.iter().filter(|m| m.id < offset_id).cloned().collect();
                // Like the real adapter: the page ends at the offset, newest
                // rows kept, returned oldest first.
                if page.len() > limit {
                    page = page.split_off(page.len() - limit);
                }
                page
            })
            .unwrap_or_default())
    }

    async fn request_media(&self, chat_id: ChatId, message_ids: Vec<MsgId>) -> anyhow::Result<()> {
        #[cfg(not(test))]
        let _ = (chat_id, message_ids);
        #[cfg(test)]
        {
            let (gate, started) = {
                let mut data = self.lock();
                data.media_requests.push((chat_id, message_ids));
                (data.media_gate.clone(), data.media_started.clone())
            };
            if let Some(started) = started {
                let _ = started.send(());
            }
            if let Some(gate) = gate {
                gate.acquire()
                    .await
                    .map_err(|_| anyhow::anyhow!("fixture media gate was closed"))?
                    .forget();
            }
        }
        Ok(())
    }

    async fn request_full_photo(&self, _chat_id: ChatId, _message_id: MsgId) -> anyhow::Result<()> {
        #[cfg(test)]
        if self.lock().fail_406 {
            return Err(rpc_406());
        }
        #[cfg(test)]
        if self.lock().fail_td_406 {
            return Err(td_406());
        }
        Ok(())
    }

    async fn request_avatars(
        &self,
        _targets: Vec<crate::model::AvatarTarget>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    async fn send(&self, message: Message) -> anyhow::Result<Acknowledgement> {
        #[cfg(test)]
        {
            let (gate, started) = {
                let data = self.lock();
                (data.send_gate.clone(), data.send_started.clone())
            };
            if let Some(started) = started {
                let _ = started.send(());
            }
            if let Some(gate) = gate {
                gate.acquire()
                    .await
                    .map_err(|_| anyhow::anyhow!("fixture send gate was closed"))?
                    .forget();
            }
        }
        let mut accepted = message;
        {
            let mut data = self.lock();
            anyhow::ensure!(!data.flood, "FLOOD_WAIT_5");
            accepted.id = data.next_id;
            data.next_id = data.next_id.saturating_add(1);
            accepted.state = SendState::Sent;
            data.messages
                .entry(accepted.chat_id)
                .or_default()
                .push(accepted.clone());
        }
        let id = accepted.id;
        self.emit(LiveEvent::Acknowledged {
            random_id: accepted.random_id,
            id,
            date: accepted.date,
        });
        self.emit(LiveEvent::NewMessage(accepted));
        Ok(Acknowledgement {
            id,
            date: chrono::Utc::now().timestamp(),
        })
    }

    async fn stickers(&self) -> anyhow::Result<Vec<crate::model::StickerRef>> {
        Ok(["🐱", "🐶", "🦊", "🐼", "🦁", "🐸", "🦄", "🐙"]
            .into_iter()
            .map(|emoji| crate::model::StickerRef {
                emoji: emoji.into(),
                has_preview: true,
                remote_id: format!("mock-sticker-{emoji}"),
                width: 512,
                height: 512,
            })
            .collect())
    }

    async fn sticker_thumbnail(
        &self,
        original: &str,
        auto_download: bool,
    ) -> Option<std::sync::Arc<crate::model::RasterImage>> {
        if !auto_download {
            return None;
        }
        // Distinct synthetic tiles exercise the same image path without network I/O.
        let shade = original.bytes().fold(0u8, u8::wrapping_add);
        let mut rgba = Vec::new();
        for y in 0..32i32 {
            for x in 0..32i32 {
                let pixel = if (x - 16).pow(2) + (y - 16).pow(2) > 225 {
                    [0, 0, 0, 0]
                } else if (11..15).contains(&y) && ((9..12).contains(&x) || (20..23).contains(&x))
                    || (y == 21 && (11..21).contains(&x))
                {
                    [20, 30, 50, 255]
                } else {
                    [shade, 180, 255 - shade, 255]
                };
                rgba.extend(pixel);
            }
        }
        Some(std::sync::Arc::new(crate::model::RasterImage {
            width: 32,
            height: 32,
            rgba: rgba.into(),
        }))
    }

    async fn send_sticker(
        &self,
        message: Message,
        _sticker: crate::model::StickerRef,
    ) -> anyhow::Result<Acknowledgement> {
        let mut accepted = message;
        {
            let mut data = self.lock();
            anyhow::ensure!(!data.flood, "FLOOD_WAIT_5");
            accepted.id = data.next_id;
            data.next_id = data.next_id.saturating_add(1);
            accepted.state = SendState::Sent;
            data.messages
                .entry(accepted.chat_id)
                .or_default()
                .push(accepted.clone());
        }
        let id = accepted.id;
        self.emit(LiveEvent::Acknowledged {
            random_id: accepted.random_id,
            id,
            date: accepted.date,
        });
        self.emit(LiveEvent::NewMessage(accepted));
        Ok(Acknowledgement {
            id,
            date: chrono::Utc::now().timestamp(),
        })
    }

    async fn send_photo(
        &self,
        chat: ChatId,
        _path: std::path::PathBuf,
        _size: (i32, i32),
        caption: String,
        _token: i64,
    ) -> anyhow::Result<Message> {
        self.mock_upload(chat, MediaKind::Photo, caption).await
    }

    async fn send_file(
        &self,
        chat_id: ChatId,
        path: std::path::PathBuf,
        _random_id: i64,
    ) -> anyhow::Result<Message> {
        let name = path.file_name().map_or_else(
            || "attachment".into(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.mock_upload(chat_id, MediaKind::from_path(&path), name)
            .await
    }

    async fn edit(&self, chat_id: ChatId, id: MsgId, text: String) -> anyhow::Result<()> {
        let mut edited = self.find(chat_id, id);
        edited.text = text;
        edited.detail = None;
        edited.rich_text = None;
        edited.edited = true;
        if let Ok(mut data) = self.data.lock() {
            if let Some(message) = data
                .messages
                .get_mut(&chat_id)
                .and_then(|f| f.iter_mut().find(|m| m.id == id))
            {
                *message = edited.clone();
            }
        }
        self.emit(LiveEvent::Edited(edited));
        Ok(())
    }

    async fn delete(&self, chat_id: ChatId, ids: Vec<MsgId>, _revoke: bool) -> anyhow::Result<()> {
        if let Ok(mut data) = self.data.lock() {
            if let Some(feed) = data.messages.get_mut(&chat_id) {
                feed.retain(|m| !ids.contains(&m.id));
            }
        }
        self.emit(LiveEvent::Deleted {
            scope: DeleteScope::Chat(chat_id),
            ids,
        });
        Ok(())
    }

    async fn forward(
        &self,
        from: ChatId,
        ids: Vec<MsgId>,
        to: ChatId,
    ) -> anyhow::Result<Vec<Message>> {
        let forwarded = {
            let mut data = self.lock();
            let sources: Vec<Message> = data
                .messages
                .get(&from)
                .map(|feed| {
                    feed.iter()
                        .filter(|message| ids.contains(&message.id))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let mut forwarded = Vec::with_capacity(sources.len());
            for mut message in sources {
                message.id = data.next_id;
                data.next_id = data.next_id.saturating_add(1);
                message.chat_id = to;
                message.outgoing = true;
                message.sender_name = "Me".into();
                message.state = SendState::Sent;
                message.random_id = 0;
                data.messages.entry(to).or_default().push(message.clone());
                forwarded.push(message);
            }
            forwarded
        };
        for message in &forwarded {
            self.emit(LiveEvent::NewMessage(message.clone()));
        }
        Ok(forwarded)
    }

    async fn read(&self, chat_id: ChatId, id: MsgId) -> anyhow::Result<()> {
        #[cfg(test)]
        {
            let should_fail = {
                let mut data = self.lock();
                let fail_next = data.fail_next_read;
                data.fail_next_read = false;
                fail_next || data.fail_reads
            };
            if should_fail {
                anyhow::bail!("fixture read failed");
            }
        }
        self.emit(LiveEvent::Read { chat_id, id });
        Ok(())
    }

    async fn vote(&self, chat: ChatId, id: MsgId, options: Vec<i32>) -> anyhow::Result<()> {
        let mut data = self.lock();
        let Some(row) = data
            .messages
            .get_mut(&chat)
            .and_then(|rows| rows.iter_mut().find(|m| m.id == id))
        else {
            anyhow::bail!("missing poll")
        };
        let Some(crate::model::MessageDetail::Poll(poll)) = row.detail.as_mut().map(Arc::make_mut)
        else {
            anyhow::bail!("missing poll")
        };
        anyhow::ensure!(poll.can_submit(&options), "invalid vote");
        poll.voters = 1;
        for (index, option) in poll.options.iter_mut().enumerate() {
            option.chosen = options.contains(&i32::try_from(index)?);
            option.percent = Some(if option.chosen { 100 } else { 0 });
            option.voters = Some(i32::from(option.chosen));
        }
        self.emit(LiveEvent::Edited(row.clone()));
        Ok(())
    }

    async fn set_task(&self, chat: ChatId, id: MsgId, task: i32, done: bool) -> anyhow::Result<()> {
        let mut data = self.lock();
        let Some(row) = data
            .messages
            .get_mut(&chat)
            .and_then(|rows| rows.iter_mut().find(|m| m.id == id))
        else {
            anyhow::bail!("missing list")
        };
        let Some(crate::model::MessageDetail::Checklist {
            tasks,
            editable: true,
        }) = row.detail.as_mut().map(Arc::make_mut)
        else {
            anyhow::bail!("missing list")
        };
        let Some(item) = tasks.iter_mut().find(|item| item.id == task) else {
            anyhow::bail!("missing task")
        };
        item.done = done;
        self.emit(LiveEvent::Edited(row.clone()));
        Ok(())
    }

    async fn react(&self, chat_id: ChatId, id: MsgId, emoji: String) -> anyhow::Result<()> {
        #[cfg(test)]
        if self.lock().fail_reacts {
            anyhow::bail!("fixture reaction failed");
        }
        let reactions = {
            let mut data = self.lock();
            let Some(message) = data
                .messages
                .get_mut(&chat_id)
                .and_then(|feed| feed.iter_mut().find(|message| message.id == id))
            else {
                return Ok(());
            };
            match message
                .reactions
                .iter_mut()
                .find(|reaction| reaction.emoji == emoji)
            {
                Some(reaction) if reaction.chosen => {
                    reaction.chosen = false;
                    reaction.count = reaction.count.saturating_sub(1);
                }
                Some(reaction) => {
                    reaction.chosen = true;
                    reaction.count = reaction.count.saturating_add(1);
                }
                None => message.reactions.push(crate::model::Reaction {
                    emoji,
                    count: 1,
                    chosen: true,
                }),
            }
            message.reactions.retain(|reaction| reaction.count > 0);
            message.reactions.clone()
        };
        self.emit(LiveEvent::Reactions {
            chat_id,
            message_id: id,
            reactions,
        });
        Ok(())
    }

    async fn available_reactions(
        &self,
        _chat_id: ChatId,
        _id: MsgId,
    ) -> anyhow::Result<Vec<String>> {
        Ok(["👍", "❤️", "🔥", "🎉", "😮", "😢", "👏", "😡"]
            .into_iter()
            .map(str::to_owned)
            .collect())
    }

    async fn pin(&self, chat_id: ChatId, pin: bool) -> anyhow::Result<()> {
        if let Ok(mut data) = self.data.lock() {
            if let Some(chat) = data.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.pinned = pin;
            }
        }
        Ok(())
    }

    async fn archive(&self, chat_id: ChatId, archive: bool) -> anyhow::Result<()> {
        if let Ok(mut data) = self.data.lock() {
            if let Some(chat) = data.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.archived = archive;
            }
        }
        Ok(())
    }

    async fn mute(&self, chat_id: ChatId, muted: bool) -> anyhow::Result<()> {
        if let Ok(mut data) = self.data.lock() {
            if let Some(chat) = data.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.muted = muted;
            }
        }
        Ok(())
    }

    async fn search(&self, query: String) -> anyhow::Result<Vec<SearchHit>> {
        let needle = query.to_lowercase();
        let mut hits: Vec<SearchHit> = self
            .lock()
            .chats
            .iter()
            .filter(|c| c.title.to_lowercase().contains(&needle))
            .map(|c| SearchHit {
                chat_id: c.id,
                message_id: None,
                title: c.title.clone(),
                snippet: c.preview.label(),
            })
            .collect();
        hits.extend(
            self.lock()
                .messages
                .values()
                .flatten()
                .filter(|m| m.text.to_lowercase().contains(&needle))
                .take(50)
                .map(|m| SearchHit {
                    chat_id: m.chat_id,
                    message_id: Some(m.id),
                    title: m.sender_name.clone(),
                    snippet: m.text.clone(),
                }),
        );
        Ok(hits)
    }

    async fn search_in_chat(
        &self,
        chat_id: ChatId,
        query: String,
    ) -> anyhow::Result<Vec<SearchHit>> {
        let needle = query.to_lowercase();
        Ok(self
            .lock()
            .messages
            .get(&chat_id)
            .map(|feed| {
                feed.iter()
                    .filter(|message| message.text.to_lowercase().contains(&needle))
                    .map(|message| SearchHit {
                        chat_id,
                        message_id: Some(message.id),
                        title: message.sender_name.clone(),
                        snippet: message.text.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn profile_photo(
        &self,
        chat: ChatId,
    ) -> Option<std::sync::Arc<crate::model::RasterImage>> {
        if chat != 11 {
            return None;
        }
        let mut rgba = Vec::with_capacity(224 * 224 * 4);
        for y in 0..224u8 {
            for x in 0..224u8 {
                rgba.extend_from_slice(&[48 + x / 2, 70 + y / 2, 210, 255]);
            }
        }
        Some(std::sync::Arc::new(crate::model::RasterImage {
            width: 224,
            height: 224,
            rgba: rgba.into(),
        }))
    }

    async fn profile(&self, chat_id: ChatId) -> anyhow::Result<Profile> {
        let chat = self.lock().chats.iter().find(|c| c.id == chat_id).cloned();
        Ok(chat.map_or_else(
            || Profile {
                chat_id,
                name: "Unknown".into(),
                username: String::new(),
                phone: String::new(),
                bio: String::new(),
                initials: "?".into(),
                color: 0,
                online: false,
                blocked: false,
            },
            |c| Profile {
                chat_id: c.id,
                name: c.title,
                username: "mock_user".into(),
                phone: String::new(),
                bio: "Fixture profile".into(),
                initials: c.initials,
                color: c.color,
                online: c.online,
                blocked: false,
            },
        ))
    }

    async fn typing(&self, chat_id: ChatId) -> anyhow::Result<()> {
        self.emit(LiveEvent::Typing {
            chat_id,
            name: "Ada".into(),
        });
        Ok(())
    }

    async fn login_phone(&self, _phone: String) -> anyhow::Result<LoginStep> {
        #[cfg(test)]
        if self.lock().fail_406 {
            return Err(rpc_406());
        }
        #[cfg(test)]
        if self.lock().fail_td_406 {
            return Err(td_406());
        }
        Ok(LoginStep::Code {
            hint: "code".into(),
        })
    }

    async fn login_code(&self, code: String) -> anyhow::Result<LoginStep> {
        anyhow::ensure!(!code.trim().is_empty(), "invalid code");
        Ok(LoginStep::Password { hint: "2FA".into() })
    }

    async fn login_password(&self, _password: String) -> anyhow::Result<LoginStep> {
        Ok(LoginStep::LoggedIn)
    }

    async fn login_qr(&self) -> anyhow::Result<LoginStep> {
        Ok(LoginStep::QrCode("tg://login?token=mock".into()))
    }

    async fn login_qr_wait(&self) -> anyhow::Result<LoginStep> {
        Ok(LoginStep::LoggedIn)
    }

    async fn sign_out(&self) -> anyhow::Result<()> {
        Ok(())
    }

    async fn clear_cache(&self) -> anyhow::Result<usize> {
        Ok(0)
    }

    #[cfg(test)]
    async fn estimated_file_bytes(&self) -> anyhow::Result<Option<i64>> {
        let bytes = self
            .lock()
            .file_bytes
            .ok_or_else(|| anyhow::anyhow!("fixture estimate failed"))?;
        Ok(Some(bytes))
    }

    async fn optimize_storage(&self, limit: crate::persist::StorageLimit) -> anyhow::Result<i64> {
        #[cfg(not(test))]
        let _ = limit;
        #[cfg(test)]
        {
            let mut data = self.lock();
            data.optimize_calls.push(limit);
            anyhow::ensure!(!data.fail_optimize, "fixture optimize failed");
        }
        Ok(0)
    }
}

impl MockTg {
    async fn mock_upload(
        &self,
        chat_id: ChatId,
        media: MediaKind,
        name: String,
    ) -> anyhow::Result<Message> {
        #[cfg(test)]
        let (upload_gate, fail_uploads) = {
            let data = self.lock();
            if let Some(started) = &data.upload_started {
                let _ = started.send(());
            }
            (data.upload_gate.clone(), data.fail_uploads)
        };
        #[cfg(test)]
        if let Some(gate) = upload_gate {
            gate.acquire()
                .await
                .map_err(|_| anyhow::anyhow!("fixture upload gate was closed"))?
                .forget();
        }
        #[cfg(test)]
        anyhow::ensure!(!fail_uploads, "fixture upload failed");
        let mut sent = Message {
            id: 0,
            chat_id,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0x52_88_c1,
            text: name,
            rich_text: None,
            detail: None,
            date: chrono::Utc::now().timestamp(),
            outgoing: true,
            state: SendState::Sent,
            reply: None,
            media: Some(media),
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            random_id: 0,
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
            reactions: Vec::new(),
        };
        {
            let mut data = self.lock();
            sent.id = data.next_id;
            data.next_id = data.next_id.saturating_add(1);
            data.messages.entry(chat_id).or_default().push(sent.clone());
        }
        self.emit(LiveEvent::NewMessage(sent.clone()));
        Ok(sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_returns_fixtures_and_acknowledges_sends() {
        let mock = MockTg::new();
        let mut live = mock.subscribe();
        assert_eq!(mock.chats().await.expect("fixture chats").len(), 6);
        let sent = Message {
            id: -1,
            chat_id: 10,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0,
            text: "hello".into(),
            rich_text: None,
            detail: None,
            date: 1,
            outgoing: true,
            state: SendState::Sending,
            reply: None,
            media: None,
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
            random_id: 77,
            reactions: Vec::new(),
        };
        let ack = mock.send(sent).await.expect("send");
        assert!(ack.id > 0);
        assert!(matches!(
            live.recv().await.expect("live event"),
            LiveEvent::Acknowledged { random_id: 77, .. }
        ));
    }
}
