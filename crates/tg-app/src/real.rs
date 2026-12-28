//! Real Telegram adapter implementing the app-level [`TgClient`] contract.
//!
//! Every grammers interaction is confined to this module. It keeps the
//! `AuthSession` (and therefore the SQLite session and sender-pool runner)
//! alive for the whole application, translates live TL updates into app
//! [`LiveEvent`]s and maps protocol snapshots into plain UI models.
//!
//! Kept above the 150-line soft limit deliberately: splitting the trait impl
//! would scatter the peer cache and the update bridge, which must agree.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _, Result};
use tg_core::tg::auth_session::{AuthSession, AuthStep};
use tg_core::tg::client::{self, DialogInfo, DialogKind, FolderInfo, MessageInfo as CoreMessage};
use tg_core::tg::downloader::{
    DownloadableMessage, MediaKind as CoreMediaKind, UndecodableMedia, UnsupportedMedia,
};
use tg_core::tg::updates::{self, DeleteScope as CoreDeleteScope, LiveEvent as CoreLiveEvent};
use tg_core::tg::{Client, PeerId, PeerRef};
use tokio::sync::{broadcast, Mutex, OnceCell, RwLock, Semaphore};
use tokio::task::JoinSet;

use crate::client::{Acknowledgement, LiveEvent, TgClient};
use crate::delta::{LoginStep, Profile};
use crate::model::{
    initials, Chat, ChatId, ChatKind, DeleteScope, Folder, MediaKind, Message, MsgId, Preview,
    RasterImage, Reaction, Reply, SearchHit, SendState,
};

/// How many dialogs to load per page and hold in memory.
pub const DIALOG_PAGE: usize = 100;
/// Upper bound for cached conversations.
pub const DIALOG_CAP: usize = 1_000;
const MEDIA_MESSAGE_CAP: usize = 1_000;
const SENDER_PEER_CAP: usize = 512;
const AVATAR_REQUEST_CAP: usize = 32;
const AVATAR_RETRY_COOLDOWN: Duration = Duration::from_secs(60);
const MEDIA_RETRY_COOLDOWN: Duration = Duration::from_secs(30);
/// Retry delay for media that can never decode; the bounded retry cache evicts it.
const UNSUPPORTED_MEDIA_RETRY: Duration = Duration::from_secs(365 * 24 * 3600);
static PROXY_BRIDGE: OnceCell<()> = OnceCell::const_new();
static AVATAR_DOWNLOADS: Semaphore = Semaphore::const_new(3);

type MediaKey = (ChatId, MsgId);

#[derive(Default)]
struct SenderPeerCache {
    peers: HashMap<i64, PeerRef>,
    insertion_order: VecDeque<i64>,
}

/// How long before a failed media preview is requested again.
///
/// A permanent failure (an animated or otherwise unrenderable sticker) is not
/// retried on the normal cooldown, so it does not flood the log and the network.
fn retry_delay(error: &anyhow::Error) -> Duration {
    if error.downcast_ref::<UnsupportedMedia>().is_some()
        || error.downcast_ref::<UndecodableMedia>().is_some()
    {
        UNSUPPORTED_MEDIA_RETRY
    } else {
        MEDIA_RETRY_COOLDOWN
    }
}

fn resolve_replies(messages: &mut [Message]) {
    let previews: HashMap<_, _> = messages
        .iter()
        .map(|message| (message.id, reply_preview(message)))
        .collect();
    for message in messages {
        if let Some(reply) = &mut message.reply {
            if let Some(preview) = previews.get(&reply.id) {
                *reply = preview.clone();
            }
        }
    }
}

impl SenderPeerCache {
    fn insert(&mut self, id: i64, peer: PeerRef) {
        if self.peers.insert(id, peer).is_none() {
            self.insertion_order.push_back(id);
        }
        while self.peers.len() > SENDER_PEER_CAP {
            let Some(oldest) = self.insertion_order.pop_front() else {
                break;
            };
            self.peers.remove(&oldest);
        }
    }
}

#[derive(Default)]
struct MediaRetryCache {
    deadlines: HashMap<MediaKey, Instant>,
    insertion_order: VecDeque<MediaKey>,
}

impl MediaRetryCache {
    fn is_suppressed(&mut self, key: MediaKey, now: Instant) -> bool {
        match self.deadlines.get(&key) {
            Some(deadline) if *deadline > now => true,
            Some(_) => {
                self.deadlines.remove(&key);
                self.insertion_order.retain(|entry| *entry != key);
                false
            }
            None => false,
        }
    }

    fn failed(&mut self, key: MediaKey, retry_at: Instant) {
        if self.deadlines.insert(key, retry_at).is_none() {
            self.insertion_order.push_back(key);
        }
        while self.deadlines.len() > MEDIA_MESSAGE_CAP {
            let Some(oldest) = self.insertion_order.pop_front() else {
                break;
            };
            self.deadlines.remove(&oldest);
        }
    }

    fn succeeded(&mut self, key: MediaKey) {
        self.deadlines.remove(&key);
        self.insertion_order.retain(|entry| *entry != key);
    }
}

#[derive(Default)]
struct MediaMessageCache {
    messages: HashMap<(ChatId, MsgId), DownloadableMessage>,
    insertion_order: VecDeque<(ChatId, MsgId)>,
}

impl MediaMessageCache {
    fn insert(&mut self, key: (ChatId, MsgId), message: DownloadableMessage) {
        if self.messages.insert(key, message).is_none() {
            self.insertion_order.push_back(key);
        }
        while self.messages.len() > MEDIA_MESSAGE_CAP {
            let Some(oldest) = self.insertion_order.pop_front() else {
                break;
            };
            self.messages.remove(&oldest);
        }
    }

    fn get(&self, key: &(ChatId, MsgId)) -> Option<&DownloadableMessage> {
        self.messages.get(key)
    }
}

/// Authorized client, peer cache and live-event bridge.
pub struct RealTg {
    client: Client,
    auth: Arc<AuthSession>,
    peers: Arc<Mutex<HashMap<ChatId, PeerRef>>>,
    sender_peers: Arc<Mutex<SenderPeerCache>>,
    reads: Arc<Mutex<HashMap<ChatId, i32>>>,
    media_messages: Arc<Mutex<MediaMessageCache>>,
    media_inflight: Arc<Mutex<HashSet<(ChatId, MsgId)>>>,
    full_photo_inflight: Arc<Mutex<HashSet<(ChatId, MsgId)>>>,
    media_retries: Arc<Mutex<MediaRetryCache>>,
    avatar_inflight: Arc<Mutex<HashSet<crate::model::AvatarTarget>>>,
    avatar_retry_after: Arc<Mutex<HashMap<crate::model::AvatarTarget, Instant>>>,
    self_id: RwLock<Option<PeerId>>,
    live: broadcast::Sender<LiveEvent>,
    update_tasks: Mutex<JoinSet<()>>,
    /// Set with `TG_READ_ONLY=1` for safe verification: no Telegram mutation.
    read_only: bool,
}

impl RealTg {
    /// Load the SQLite session and start the process-wide proxy bridge.
    ///
    /// No mutation of Telegram state happens here; this is safe for the
    /// read-only verification pass.
    ///
    /// # Errors
    /// Fails if local storage or the protocol client cannot be initialized.
    pub async fn connect(api_id: i32, api_hash: &str, session_path: &Path) -> Result<Self> {
        let session_started = tg_core::perf::start();
        PROXY_BRIDGE
            .get_or_try_init(|| async {
                if let Some(config) = tg_core::proxy_bridge::from_env()? {
                    tg_core::proxy_bridge::spawn(config).await?;
                }
                Ok::<(), anyhow::Error>(())
            })
            .await?;
        let auth = Arc::new(
            AuthSession::connect(api_id, api_hash, session_path)
                .await
                .context("open telegram session")?,
        );
        tg_core::perf::record("session_ready", session_started);
        let client = auth.client();
        let self_id = if matches!(auth.current_step().await, Some(AuthStep::LoggedIn)) {
            Some(
                client
                    .get_me()
                    .await
                    .context("load own Telegram identity")?
                    .id(),
            )
        } else {
            None
        };
        let (live, _) = broadcast::channel(256);
        let peers: Arc<Mutex<HashMap<ChatId, PeerRef>>> = Arc::new(Mutex::new(HashMap::new()));
        let sender_peers = Arc::new(Mutex::new(SenderPeerCache::default()));
        let reads: Arc<Mutex<HashMap<ChatId, i32>>> = Arc::new(Mutex::new(HashMap::new()));

        Ok(Self {
            client,
            auth,
            peers,
            sender_peers,
            reads,
            media_messages: Arc::new(Mutex::new(MediaMessageCache::default())),
            media_inflight: Arc::new(Mutex::new(HashSet::new())),
            full_photo_inflight: Arc::new(Mutex::new(HashSet::new())),
            media_retries: Arc::new(Mutex::new(MediaRetryCache::default())),
            avatar_inflight: Arc::new(Mutex::new(HashSet::new())),
            avatar_retry_after: Arc::new(Mutex::new(HashMap::new())),
            self_id: RwLock::new(self_id),
            live,
            update_tasks: Mutex::new(JoinSet::new()),
            read_only: std::env::var("TG_READ_ONLY").is_ok(),
        })
    }

    async fn start_updates(&self) {
        let Some(raw) = self.auth.take_updates().await else {
            return;
        };
        let (core_tx, mut core_rx) = tokio::sync::mpsc::channel(256);
        let client = self.client.clone();
        let live = self.live.clone();
        let media_messages = Arc::clone(&self.media_messages);
        let sender_peers = Arc::clone(&self.sender_peers);
        let self_id = *self.self_id.read().await;
        self.spawn_update_task(async move {
            let stream = async move { Box::pin(updates::stream_once(client, raw, &core_tx)).await };
            let forward = async {
                while let Some(event) = core_rx.recv().await {
                    if let CoreLiveEvent::NewMessage {
                        sender_peer: Some((sender, reference)),
                        ..
                    } = &event
                    {
                        if let Some(id) = sender.bot_api_dialog_id() {
                            sender_peers.lock().await.insert(id, *reference);
                        }
                    }
                    if let CoreLiveEvent::NewMessage {
                        peer,
                        download: Some(message),
                        ..
                    } = &event
                    {
                        let chat = chat_id(*peer);
                        let key = (chat, i64::from(message.id()));
                        media_messages.lock().await.insert(key, (**message).clone());
                    }
                    if let Some(event) = translate(event, self_id) {
                        let _ = live.send(event);
                    }
                }
            };
            // Deliver any updates already queued before reporting the lost connection.
            let (result, ()) = tokio::join!(stream, forward);
            if let Err(error) = result {
                let _ = live.send(LiveEvent::Disconnected(format!("{error:#}")));
            }
        })
        .await;
    }

    /// Receiver for app-level live events.
    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    /// True when the persisted session is already authorized.
    ///
    /// # Errors
    /// Returns the error from the authorization check.
    pub async fn is_authorized(&self) -> Result<bool> {
        Ok(matches!(
            self.auth.current_step().await,
            Some(AuthStep::LoggedIn)
        ))
    }

    fn guard_write(&self) -> Result<()> {
        if self.read_only {
            anyhow::bail!("read-only verification mode: Telegram mutations disabled");
        }
        Ok(())
    }

    async fn peer(&self, chat_id: ChatId) -> Result<PeerRef> {
        self.peers
            .lock()
            .await
            .get(&chat_id)
            .copied()
            .ok_or_else(|| anyhow!("chat {chat_id} is not loaded"))
    }

    async fn refresh_self_id(&self) -> Result<()> {
        let self_id = self
            .client
            .get_me()
            .await
            .context("load own Telegram identity")?
            .id();
        *self.self_id.write().await = Some(self_id);
        Ok(())
    }

    async fn spawn_update_task<F>(&self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.update_tasks.lock().await;
        while let Some(result) = tasks.try_join_next() {
            if result.is_err() {
                // JoinError's Display can embed a panic payload; log none.
                tracing::warn!("background task failed");
            }
        }
        tasks.spawn(future);
    }
}

/// Stable numeric id for a peer reference.
///
/// grammers represents the logged-in account's own peer with a sentinel that
/// has no Bot API dialog id. Passing it to `bot_api_dialog_id_unchecked()`
/// trips a debug assertion in grammers-session, so use a stable id instead.
const SELF_CHAT_ID: ChatId = 1 << 40;

/// Stable numeric id for a peer reference.
#[must_use]
pub fn chat_id(peer: PeerId) -> ChatId {
    peer.bot_api_dialog_id().unwrap_or(SELF_CHAT_ID)
}

const fn map_kind(kind: DialogKind) -> ChatKind {
    match kind {
        DialogKind::Saved => ChatKind::Saved,
        DialogKind::Group => ChatKind::Group,
        DialogKind::Channel => ChatKind::Channel,
        DialogKind::User | DialogKind::Contact | DialogKind::Bot => ChatKind::Private,
    }
}

fn preview_of(info: &DialogInfo) -> Preview {
    let text = info.preview.trim();
    if let Some((name, body)) = text.split_once(": ") {
        if !name.is_empty() && !name.contains(' ') {
            return Preview::Sender {
                name: name.to_owned(),
                color: 0x6a_b3_f3,
                text: body.to_owned(),
            };
        }
    }
    if ["Photo", "Sticker", "GIF", "Video", "File"].contains(&text) {
        let kind = match text {
            "Sticker" => MediaKind::Sticker,
            "GIF" => MediaKind::Gif,
            "Video" => MediaKind::Video,
            "File" => MediaKind::File,
            _ => MediaKind::Photo,
        };
        return Preview::Media {
            kind,
            caption: String::new(),
        };
    }
    Preview::Text(text.to_owned())
}

fn map_chat(info: DialogInfo) -> Chat {
    let preview = preview_of(&info);
    let id = chat_id(info.peer.id);
    let title = if info.title.is_empty() {
        format!("Chat {id}")
    } else {
        info.title.clone()
    };
    let avatar = info.photo.map(|photo| {
        Arc::new(RasterImage {
            width: photo.width,
            height: photo.height,
            rgba: Arc::from(photo.bytes),
        })
    });
    Chat {
        id,
        initials: initials(&title),
        color: 0x52_88_c1,
        avatar,
        title,
        kind: map_kind(info.kind),
        private_user_id: None,
        is_contact: info.kind == DialogKind::Contact,
        is_bot: info.kind == DialogKind::Bot,
        preview,
        preview_outgoing: false,
        preview_read: false,
        verified: false,
        date: i64::from(info.date_ts),
        unread: u32::try_from(info.unread_count.max(0)).unwrap_or(u32::MAX),
        pinned: info.is_pinned,
        order: 0,
        muted: info.muted,
        archived: info.is_archived,
        unread_mark: info.unread_mark,
        online: false,
        draft: String::new(),
        folders: vec![0],
        server_folders: Vec::new(),
        has_photo: true,
    }
}

fn map_message(info: CoreMessage, chat: ChatId, self_id: Option<PeerId>) -> Message {
    let outgoing = info.is_outgoing || info.sender.is_some_and(|sender| Some(sender) == self_id);
    let state = if info.failed {
        SendState::Failed
    } else if info.is_read && outgoing {
        SendState::Read
    } else {
        SendState::Sent
    };
    let media_dimensions = info.media.as_ref().and_then(|media| media.dimensions);
    let sender_id = info.sender.map_or(chat, chat_id);
    Message {
        id: i64::from(info.id),
        chat_id: chat,
        sender_id,
        sender_name: if outgoing {
            "Me".into()
        } else {
            info.sender_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| "Unknown sender".into())
        },
        sender_color: crate::model::sender_color(sender_id),
        text: info.text,
        rich_text: Some(info.rich_text),
        detail: None,
        date: i64::from(info.date),
        outgoing,
        state,
        reply: info.reply_to.map(|id| match info.reply_preview {
            Some(preview) => Reply::from_text(i64::from(id), preview.sender, &preview.text),
            None => Reply {
                id: i64::from(id),
                sender: "Message".into(),
                snippet: "Original message".into(),
            },
        }),
        media: info.media.map(|media| match media.kind {
            CoreMediaKind::Photo => MediaKind::Photo,
            CoreMediaKind::Sticker => MediaKind::Sticker,
        }),
        media_dimensions,
        media_path: info.media_path,
        media_image: None,
        edited: info.edited,
        reactions: info.reactions.into_iter().map(Reaction::from).collect(),
        views: 0,
        media_duration: 0,
        author_signature: String::new(),
        random_id: info.random_id,
    }
}

fn reply_preview(message: &Message) -> Reply {
    Reply::from_message(message)
}

fn map_folder(info: FolderInfo) -> Folder {
    Folder {
        id: i64::from(info.id),
        title: info.title,
        icon: "folder".into(),
        include_peers: info.include_peers.into_iter().map(chat_id).collect(),
        exclude_peers: info.exclude_peers.into_iter().map(chat_id).collect(),
        contacts: info.contacts,
        non_contacts: info.non_contacts,
        bots: info.bots,
        groups: info.groups,
        broadcasts: info.broadcasts,
        exclude_muted: info.exclude_muted,
        exclude_read: info.exclude_read,
        exclude_archived: info.exclude_archived,
        archived: info.id == 1,
        ..Folder::default()
    }
}

fn map_step(step: AuthStep) -> LoginStep {
    match step {
        AuthStep::CodeRequired => LoginStep::Code {
            hint: "code".into(),
        },
        AuthStep::PasswordRequired => LoginStep::Password { hint: "2FA".into() },
        AuthStep::LoggedIn => LoginStep::LoggedIn,
    }
}

fn translate(event: CoreLiveEvent, self_id: Option<PeerId>) -> Option<LiveEvent> {
    let id_of = chat_id;
    match event {
        CoreLiveEvent::NewMessage { peer, message, .. } => {
            // Peers are registered by `chats()`; an unknown chat still gets a
            // message bubble, but its header falls back until the next poll.
            Some(LiveEvent::NewMessage(map_message(
                message,
                id_of(peer),
                self_id,
            )))
        }
        CoreLiveEvent::MessageEdited { peer, message } => Some(LiveEvent::Edited(map_message(
            message,
            id_of(peer),
            self_id,
        ))),
        CoreLiveEvent::MessagesDeleted { scope, ids } => Some(LiveEvent::Deleted {
            scope: match scope {
                CoreDeleteScope::NonChannel => DeleteScope::NonChannel,
                CoreDeleteScope::Channel(peer) => DeleteScope::Chat(id_of(peer)),
            },
            ids: ids.into_iter().map(i64::from).collect(),
        }),
        CoreLiveEvent::MessageId { nonce, id } => Some(LiveEvent::Acknowledged {
            random_id: nonce,
            id: i64::from(id),
            date: chrono::Utc::now().timestamp(),
        }),
        CoreLiveEvent::OutboxRead { peer, max_id } => Some(LiveEvent::Read {
            chat_id: id_of(peer),
            id: i64::from(max_id),
        }),
        CoreLiveEvent::Reactions {
            peer,
            message_id,
            reactions,
        } => Some(LiveEvent::Reactions {
            chat_id: id_of(peer),
            message_id: i64::from(message_id),
            reactions: reactions.into_iter().map(Reaction::from).collect(),
        }),
        CoreLiveEvent::Typing { peer, .. } => Some(LiveEvent::Typing {
            chat_id: id_of(peer),
            name: "Peer".into(),
        }),
        CoreLiveEvent::Presence { peer, status } => Some(LiveEvent::Presence {
            chat_id: id_of(peer),
            online: matches!(status, tg_core::tg::profile::Presence::OnlineUntil(_)),
        }),
    }
}

impl TgClient for RealTg {
    async fn chats(&self) -> Result<Vec<Chat>> {
        let dialogs_started = tg_core::perf::start();
        // The first page returns to the worker; the rest stream as live events
        // so the window paints the chat list before all dialogs are fetched.
        let (first_tx, first_rx) = tokio::sync::oneshot::channel();
        let client = self.client.clone();
        let live = self.live.clone();
        let peers = Arc::clone(&self.peers);
        let reads = Arc::clone(&self.reads);
        self.spawn_update_task(async move {
            let mut iter = client::new_dialog_iter(&client);
            let mut loaded = 0usize;
            let mut first = Some(first_tx);
            loop {
                match client::list_dialogs(&mut iter, DIALOG_PAGE).await {
                    Ok(page) => {
                        loaded = loaded.saturating_add(page.dialogs.len());
                        {
                            let mut peers = peers.lock().await;
                            let mut reads = reads.lock().await;
                            for info in &page.dialogs {
                                let id = chat_id(info.peer.id);
                                peers.insert(id, info.peer);
                                reads.insert(id, info.read_outbox_max_id);
                            }
                        }
                        let chats: Vec<Chat> = page.dialogs.into_iter().map(map_chat).collect();
                        match first.take() {
                            Some(tx) => {
                                let _ = tx.send(Ok(chats));
                            }
                            None if !chats.is_empty() => {
                                let _ = live.send(LiveEvent::DialogPage(chats));
                            }
                            None => {}
                        }
                        if page.exhausted || loaded >= DIALOG_CAP {
                            break;
                        }
                    }
                    Err(error) => {
                        if let Some(tx) = first.take() {
                            let _ = tx.send(Err(error));
                        } else {
                            tracing::warn!(
                                class = crate::td_live::error_class(&error),
                                "dialog paging stopped"
                            );
                        }
                        break;
                    }
                }
            }
        })
        .await;
        let chats = first_rx.await.context("dialog loading stopped")??;
        tg_core::perf::record("first_dialogs", dialogs_started);
        self.start_updates().await;
        Ok(chats)
    }

    async fn folders(&self) -> Result<Vec<Folder>> {
        let mut folders: Vec<Folder> = client::list_folders(&self.client)
            .await?
            .into_iter()
            .map(map_folder)
            .collect();
        folders.insert(
            0,
            Folder {
                id: 0,
                title: "All Chats".into(),
                icon: "chats".into(),
                archived: false,
                ..Folder::default()
            },
        );
        folders.insert(
            1,
            Folder {
                id: 1,
                title: "Archived".into(),
                icon: "archive".into(),
                archived: true,
                ..Folder::default()
            },
        );
        Ok(folders)
    }

    async fn history(
        &self,
        chat_id: ChatId,
        offset_id: MsgId,
        limit: usize,
    ) -> Result<Vec<Message>> {
        let peer = self.peer(chat_id).await?;
        let read = self.reads.lock().await.get(&chat_id).copied().unwrap_or(0);
        let offset = if offset_id == i64::MAX {
            None
        } else {
            Some(i32::try_from(offset_id.max(0)).unwrap_or(i32::MAX))
        };
        let history = {
            let known_senders = self.sender_peers.lock().await.peers.clone();
            client::get_history(&self.client, &peer, read, limit, offset, &known_senders).await?
        };
        {
            let mut cached = self.sender_peers.lock().await;
            for (sender_id, reference) in &history.sender_peers {
                cached.insert(*sender_id, *reference);
            }
        }
        {
            let mut cached = self.media_messages.lock().await;
            for (message_id, message) in &history.downloads {
                cached.insert((chat_id, i64::from(*message_id)), message.clone());
            }
        }
        let self_id = *self.self_id.read().await;
        let mut messages: Vec<_> = history
            .messages
            .iter()
            .cloned()
            .map(|message| map_message(message, chat_id, self_id))
            .collect();
        resolve_replies(&mut messages);
        Ok(messages)
    }

    async fn request_media(&self, chat_id: ChatId, message_ids: Vec<MsgId>) -> Result<()> {
        let cache_dir = tg_core::tg::downloader::media_cache_dir()
            .context("media cache directory unavailable")?;
        let downloads: Vec<_> = {
            let cached = self.media_messages.lock().await;
            message_ids
                .into_iter()
                .take(32)
                .filter_map(|id| {
                    cached
                        .get(&(chat_id, id))
                        .cloned()
                        .map(|message| (id, message))
                })
                .collect()
        };

        for (message_id, message) in downloads {
            let key = (chat_id, message_id);
            if self
                .media_retries
                .lock()
                .await
                .is_suppressed(key, Instant::now())
            {
                continue;
            }
            if !self.media_inflight.lock().await.insert(key) {
                continue;
            }

            let client = self.client.clone();
            let cache_dir = cache_dir.clone();
            let live = self.live.clone();
            let inflight = Arc::clone(&self.media_inflight);
            let retries = Arc::clone(&self.media_retries);
            self.spawn_update_task(async move {
                match message.download_preview(&client, &cache_dir).await {
                    Ok(path) => {
                        retries.lock().await.succeeded(key);
                        if live
                            .send(LiveEvent::MediaReady {
                                chat_id,
                                message_id,
                                path,
                                image: None,
                            })
                            .is_err()
                        {
                            tracing::debug!(chat_id, message_id, "media update has no listeners");
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            chat_id,
                            message_id,
                            class = crate::td_live::error_class(&error),
                            "media preview failed"
                        );
                        retries
                            .lock()
                            .await
                            .failed(key, Instant::now() + retry_delay(&error));
                    }
                }
                inflight.lock().await.remove(&key);
            })
            .await;
        }
        Ok(())
    }

    async fn request_full_photo(&self, chat_id: ChatId, message_id: MsgId) -> Result<()> {
        let Some(message) = self
            .media_messages
            .lock()
            .await
            .get(&(chat_id, message_id))
            .cloned()
        else {
            anyhow::bail!("photo is no longer available for download");
        };
        let key = (chat_id, message_id);
        if !self.full_photo_inflight.lock().await.insert(key) {
            return Ok(());
        }

        let client = self.client.clone();
        let live = self.live.clone();
        let inflight = Arc::clone(&self.full_photo_inflight);
        self.spawn_update_task(async move {
            let result = match tg_core::tg::downloader::media_cache_dir() {
                Some(cache_dir) => message.download_lightbox(&client, &cache_dir).await,
                None => Err(anyhow!("media cache directory unavailable")),
            };
            match result {
                Ok(pixels) => {
                    let image = Arc::new(RasterImage {
                        width: pixels.width,
                        height: pixels.height,
                        rgba: Arc::from(pixels.bytes),
                    });
                    if live
                        .send(LiveEvent::FullPhotoReady {
                            chat_id,
                            message_id,
                            image,
                        })
                        .is_err()
                    {
                        tracing::debug!(chat_id, message_id, "lightbox update has no listeners");
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        chat_id,
                        message_id,
                        class = crate::td_live::error_class(&error),
                        "full photo request failed"
                    );
                    if live
                        .send(LiveEvent::FullPhotoFailed {
                            chat_id,
                            message_id,
                            error: error.to_string(),
                        })
                        .is_err()
                    {
                        tracing::debug!(chat_id, message_id, "lightbox error has no listeners");
                    }
                }
            }
            inflight.lock().await.remove(&key);
        })
        .await;
        Ok(())
    }

    async fn request_avatars(&self, targets: Vec<crate::model::AvatarTarget>) -> Result<()> {
        for target in targets.into_iter().take(AVATAR_REQUEST_CAP) {
            let reference = match target {
                crate::model::AvatarTarget::Chat(id) => self.peers.lock().await.get(&id).copied(),
                crate::model::AvatarTarget::Sender(id) => {
                    self.sender_peers.lock().await.peers.get(&id).copied()
                }
            };
            let Some(reference) = reference else {
                continue;
            };

            let now = Instant::now();
            let cooling_down = self
                .avatar_retry_after
                .lock()
                .await
                .get(&target)
                .is_some_and(|retry_at| *retry_at > now);
            if cooling_down || !self.avatar_inflight.lock().await.insert(target) {
                continue;
            }

            let client = self.client.clone();
            let live = self.live.clone();
            let inflight = Arc::clone(&self.avatar_inflight);
            let retry_after = Arc::clone(&self.avatar_retry_after);
            self.spawn_update_task(async move {
                let result = async {
                    let _permit = AVATAR_DOWNLOADS
                        .acquire()
                        .await
                        .context("avatar download queue closed")?;
                    client::load_avatar_for_peer(&client, reference).await
                }
                .await;

                match result {
                    Ok(Some(photo)) => {
                        let image = Arc::new(RasterImage {
                            width: photo.width,
                            height: photo.height,
                            rgba: Arc::from(photo.bytes),
                        });
                        if live.send(LiveEvent::AvatarReady { target, image }).is_err() {
                            retry_after
                                .lock()
                                .await
                                .insert(target, Instant::now() + AVATAR_RETRY_COOLDOWN);
                        }
                    }
                    Ok(None) => {
                        retry_after
                            .lock()
                            .await
                            .insert(target, Instant::now() + AVATAR_RETRY_COOLDOWN);
                    }
                    Err(error) => {
                        tracing::debug!(
                            class = crate::td_live::error_class(&error),
                            "avatar request failed"
                        );
                        retry_after
                            .lock()
                            .await
                            .insert(target, Instant::now() + AVATAR_RETRY_COOLDOWN);
                    }
                }
                inflight.lock().await.remove(&target);
            })
            .await;
        }
        Ok(())
    }

    async fn send(&self, message: Message) -> Result<Acknowledgement> {
        self.guard_write()?;
        let peer = self.peer(message.chat_id).await?;
        let ack = tg_core::text_send::send(
            &self.client,
            peer,
            message.text,
            message.random_id,
            message.reply.and_then(|reply| i32::try_from(reply.id).ok()),
        )
        .await?;
        Ok(Acknowledgement {
            id: i64::from(ack.id),
            date: ack
                .date
                .map_or_else(|| chrono::Utc::now().timestamp(), i64::from),
        })
    }

    async fn edit(&self, chat_id: ChatId, id: MsgId, text: String) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::edit_message(&self.client, &peer, i32::try_from(id)?, &text).await
    }

    async fn stickers(&self) -> Result<Vec<crate::model::StickerRef>> {
        // The frozen grammers path has no sticker catalogue; the picker
        // simply stays empty there (TDLib is the development backend).
        Ok(Vec::new())
    }

    async fn send_sticker(
        &self,
        _message: Message,
        _sticker: crate::model::StickerRef,
    ) -> Result<Acknowledgement> {
        anyhow::bail!("sticker sending requires the TDLib backend")
    }

    async fn send_file(
        &self,
        chat_id: ChatId,
        path: std::path::PathBuf,
        _random_id: i64,
    ) -> Result<Message> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        // Cancellation belongs to a future upload UI; a dropped sender never fires.
        let (_cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
        let sent = Box::pin(tg_core::tg::actions::send_file(
            &self.client,
            peer,
            &path,
            String::new(),
            cancel_rx,
            |_| {},
        ))
        .await?
        .ok_or_else(|| anyhow!("the upload was cancelled"))?;
        // The sent copy is not part of the history page, so remember it here or
        // its preview could never be downloaded.
        self.media_messages.lock().await.insert(
            (chat_id, i64::from(sent.id())),
            tg_core::tg::downloader::DownloadableMessage::from_message(sent.clone()),
        );
        let info = client::message_info(&sent, i32::MAX);
        let self_id = *self.self_id.read().await;
        Ok(map_message(info, chat_id, self_id))
    }

    async fn delete(&self, chat_id: ChatId, ids: Vec<MsgId>, revoke: bool) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        let ids: Result<Vec<i32>> = ids
            .into_iter()
            .map(|id| i32::try_from(id).map_err(anyhow::Error::from))
            .collect();
        tg_core::tg::actions::delete_messages(&self.client, &peer, &ids?, revoke).await
    }

    async fn forward(&self, from: ChatId, ids: Vec<MsgId>, to: ChatId) -> Result<Vec<Message>> {
        self.guard_write()?;
        let source = self.peer(from).await?;
        let target = self.peer(to).await?;
        let self_id = *self.self_id.read().await;
        let mut forwarded = Vec::with_capacity(ids.len());
        for id in ids {
            let id = i32::try_from(id).context("message id is out of range")?;
            let Some((info, download)) =
                tg_core::tg::actions::forward_message(&self.client, source, target, id).await?
            else {
                continue;
            };
            let message_id = i64::from(info.id);
            self.media_messages
                .lock()
                .await
                .insert((to, message_id), download);
            forwarded.push(map_message(info, to, self_id));
        }
        Ok(forwarded)
    }

    async fn read(&self, chat_id: ChatId, id: MsgId) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::mark_as_read_up_to(&self.client, &peer, id).await
    }

    async fn react(&self, chat_id: ChatId, id: MsgId, emoji: String) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::send_reaction(&self.client, peer, i32::try_from(id)?, &emoji).await
    }

    async fn available_reactions(&self, _chat_id: ChatId, _id: MsgId) -> Result<Vec<String>> {
        // Frozen grammers path has no available-reactions call (ADR 0010).
        anyhow::bail!("available reactions require the TDLib backend")
    }

    async fn pin(&self, chat_id: ChatId, pin: bool) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::pin_dialog(&self.client, peer, pin).await
    }

    async fn archive(&self, chat_id: ChatId, archive: bool) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::archive_dialog(&self.client, peer, archive).await
    }

    async fn mute(&self, _chat_id: ChatId, _muted: bool) -> Result<()> {
        anyhow::bail!("mute requires the TDLib backend")
    }

    async fn search(&self, query: String) -> Result<Vec<SearchHit>> {
        let mut hits: Vec<SearchHit> = tg_core::tg::search::search_peers(&self.client, &query)
            .await?
            .into_iter()
            .map(|hit| SearchHit {
                chat_id: chat_id(hit.peer.id),
                message_id: hit.message_id.map(i64::from),
                title: hit.title,
                snippet: hit.preview,
            })
            .collect();
        let (messages, _) = tg_core::tg::search::GlobalCursor::new(&self.client, &query)
            .page()
            .await?;
        hits.extend(messages.into_iter().map(|hit| SearchHit {
            chat_id: chat_id(hit.peer.id),
            message_id: hit.message_id.map(i64::from),
            title: hit.title,
            snippet: hit.preview,
        }));
        Ok(hits)
    }

    async fn search_in_chat(&self, chat_id: ChatId, query: String) -> Result<Vec<SearchHit>> {
        let peer = self.peer(chat_id).await?;
        let (messages, _) = tg_core::tg::search::ChatCursor::new(&self.client, peer, &query)
            .page()
            .await?;
        Ok(messages
            .into_iter()
            .map(|message| SearchHit {
                chat_id,
                message_id: Some(i64::from(message.id)),
                title: message
                    .sender_name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| "Message".into()),
                snippet: message.text,
            })
            .collect())
    }

    async fn profile(&self, chat_id: ChatId) -> Result<Profile> {
        let peer = self.peer(chat_id).await?;
        let info = tg_core::tg::profile::get(&self.client, peer).await?;
        Ok(Profile {
            chat_id,
            name: info.name,
            username: info.username,
            phone: String::new(),
            bio: String::new(),
            initials: chat_id.to_string().chars().take(1).collect(),
            color: 0x52_88_c1,
            online: matches!(
                info.presence,
                tg_core::tg::profile::Presence::OnlineUntil(_)
            ),
            blocked: false,
        })
    }

    async fn typing(&self, chat_id: ChatId) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::send_typing(&self.client, peer).await;
        Ok(())
    }

    async fn login_phone(&self, phone: String) -> Result<LoginStep> {
        Ok(map_step(self.auth.submit_phone(&phone).await?))
    }

    async fn login_code(&self, code: String) -> Result<LoginStep> {
        let step = self.auth.submit_code(&code).await?;
        if matches!(step, AuthStep::LoggedIn) {
            self.refresh_self_id().await?;
        }
        Ok(map_step(step))
    }

    async fn login_password(&self, password: String) -> Result<LoginStep> {
        let step = self.auth.submit_password(&password).await?;
        if matches!(step, AuthStep::LoggedIn) {
            self.refresh_self_id().await?;
        }
        Ok(map_step(step))
    }

    async fn login_qr(&self) -> Result<LoginStep> {
        // Frozen grammers path has no QR sign-in (ADR 0010).
        anyhow::bail!("QR sign-in requires the TDLib backend")
    }

    async fn login_qr_wait(&self) -> Result<LoginStep> {
        anyhow::bail!("QR sign-in requires the TDLib backend")
    }

    async fn sign_out(&self) -> Result<()> {
        self.guard_write()?;
        self.client
            .sign_out()
            .await
            .map(|_| ())
            .context("sign out of Telegram")
    }

    async fn clear_cache(&self) -> Result<usize> {
        tg_core::tg::downloader::clear_media_cache()
            .await
            .context("clear media cache")
    }

    async fn optimize_storage(&self, _limit: crate::persist::StorageLimit) -> Result<i64> {
        anyhow::bail!("storage optimization requires the TDLib backend")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::tg::client::ReplyPreview as CoreReplyPreview;

    fn message(id: i64, text: &str, reply: Option<Reply>) -> Message {
        Message {
            id,
            chat_id: 10,
            sender_id: 20,
            sender_name: format!("Sender {id}"),
            sender_color: 0,
            text: text.into(),
            rich_text: None,
            detail: None,
            date: 0,
            outgoing: false,
            state: SendState::Sent,
            reply,
            media: None,
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            reactions: Vec::new(),
            random_id: 0,
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
        }
    }

    #[test]
    fn undecodable_media_is_not_retried_on_the_normal_cooldown() {
        let error = anyhow::Error::new(tg_core::tg::downloader::UndecodableMedia);
        assert_eq!(retry_delay(&error), UNSUPPORTED_MEDIA_RETRY);
    }

    #[test]
    fn failed_media_requests_wait_for_the_retry_cooldown() {
        let key = (10, 20);
        let now = Instant::now();
        let mut retries = MediaRetryCache::default();

        assert!(!retries.is_suppressed(key, now));
        retries.failed(key, now + MEDIA_RETRY_COOLDOWN);
        assert!(retries.is_suppressed(key, now + Duration::from_secs(1)));
        assert!(!retries.is_suppressed(key, now + MEDIA_RETRY_COOLDOWN));
    }

    #[test]
    fn unrenderable_media_is_not_retried_on_the_normal_cooldown() {
        let unsupported = anyhow::Error::new(UnsupportedMedia("animated sticker".into()));
        let transient = anyhow::anyhow!("download media chunk");

        assert_eq!(retry_delay(&unsupported), UNSUPPORTED_MEDIA_RETRY);
        assert_eq!(retry_delay(&transient), MEDIA_RETRY_COOLDOWN);
    }

    #[test]
    fn history_replies_resolve_to_the_original_sender_and_text() {
        let target = message(7, "quoted words", None);
        let reply = message(
            8,
            "response",
            Some(Reply {
                id: 7,
                sender: "Message".into(),
                snippet: "Original message".into(),
            }),
        );
        let mut messages = vec![target, reply];

        resolve_replies(&mut messages);

        assert_eq!(
            messages[1].reply,
            Some(Reply {
                id: 7,
                sender: "Sender 7".into(),
                snippet: "quoted words".into(),
            })
        );
    }

    #[test]
    fn incoming_message_keeps_the_real_sender_name() {
        let info = CoreMessage {
            text: "hello".into(),
            rich_text: "hello".into(),
            is_outgoing: false,
            sender: Some(PeerId::user(42).expect("valid user id")),
            sender_name: Some("Ada Lovelace".into()),
            date: 10,
            id: 7,
            random_id: 0,
            reactions: Vec::new(),
            reply_to: None,
            reply_preview: None,
            failed: false,
            is_read: true,
            edited: false,
            media: None,
            media_path: None,
        };
        let message = map_message(info, 42, None);
        assert_eq!(message.sender_name, "Ada Lovelace");
        assert!(!message.outgoing);
    }

    #[test]
    fn outgoing_flag_is_preserved_even_when_sender_is_not_self() {
        let info = message_info(true, PeerId::user(84).expect("valid sender id"));
        let message = map_message(info, 42, Some(PeerId::user(42).expect("valid self id")));
        assert!(message.outgoing);
    }

    #[test]
    fn self_authored_group_message_is_outgoing() {
        let self_id = PeerId::user(42).expect("valid self id");
        let info = message_info(false, self_id);
        let message = map_message(info, -1007, Some(self_id));
        assert!(message.outgoing);
        assert_eq!(message.sender_id, 42);
    }

    #[test]
    fn a_reply_outside_the_page_uses_the_fetched_preview() {
        let mut info = message_info(false, PeerId::user(42).expect("valid user id"));
        info.reply_to = Some(5);
        info.reply_preview = Some(CoreReplyPreview {
            sender: "Ada".into(),
            text: "the original".into(),
        });
        let message = map_message(info, 42, None);
        let reply = message.reply.expect("reply");
        assert_eq!(reply.sender, "Ada");
        assert_eq!(reply.snippet, "the original");
    }

    #[test]
    fn incoming_senders_keep_a_stable_distinct_colour() {
        let ada = PeerId::user(42).expect("valid user id");
        let bob = PeerId::user(43).expect("valid user id");
        let first = map_message(message_info(false, ada), 10, None);
        let again = map_message(message_info(false, ada), 10, None);
        let other = map_message(message_info(false, bob), 10, None);
        assert_eq!(first.sender_color, again.sender_color);
        assert_ne!(first.sender_color, other.sender_color);
    }

    fn message_info(is_outgoing: bool, sender: PeerId) -> CoreMessage {
        CoreMessage {
            text: "hello".into(),
            rich_text: "hello".into(),
            is_outgoing,
            sender: Some(sender),
            sender_name: Some("Test sender".into()),
            date: 10,
            id: 7,
            random_id: 0,
            reactions: Vec::new(),
            reply_to: None,
            reply_preview: None,
            failed: false,
            is_read: true,
            edited: false,
            media: None,
            media_path: None,
        }
    }

    #[test]
    fn chat_id_is_stable_for_a_peer() {
        let peer = PeerId::user(42).expect("valid user id");
        assert_eq!(chat_id(peer), 42);
    }

    #[test]
    fn self_user_is_mapped_without_panicking() {
        let id = chat_id(PeerId::self_user());
        assert_eq!(id, 1 << 40);
    }

    #[test]
    fn dialog_kind_maps_to_chat_kind() {
        assert_eq!(map_kind(DialogKind::Group), ChatKind::Group);
        assert_eq!(map_kind(DialogKind::Saved), ChatKind::Saved);
        assert_eq!(map_kind(DialogKind::Bot), ChatKind::Private);
    }

    #[test]
    fn auth_steps_map_to_login_screens() {
        assert_eq!(
            map_step(AuthStep::CodeRequired),
            LoginStep::Code {
                hint: "code".into()
            }
        );
        assert_eq!(map_step(AuthStep::LoggedIn), LoginStep::LoggedIn);
    }
}
