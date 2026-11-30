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
use std::path::Path;
use std::sync::Arc;

use anyhow::{anyhow, Context as _, Result};
use tg_core::tg::auth_session::{AuthSession, AuthStep};
use tg_core::tg::client::{self, DialogInfo, DialogKind, FolderInfo, MessageInfo as CoreMessage};
use tg_core::tg::downloader::{DownloadableMessage, MediaKind as CoreMediaKind};
use tg_core::tg::updates::{self, DeleteScope as CoreDeleteScope, LiveEvent as CoreLiveEvent};
use tg_core::tg::{Client, PeerId, PeerRef};
use tokio::sync::{broadcast, Mutex, OnceCell, RwLock};
use tokio::task::JoinSet;

use crate::client::{Acknowledgement, LiveEvent, TgClient};
use crate::delta::{LoginStep, Profile};
use crate::model::{
    initials, Chat, ChatId, ChatKind, DeleteScope, Folder, MediaKind, Message, MsgId, Preview,
    RasterImage, SearchHit, SendState,
};

/// How many dialogs to load per page and hold in memory.
pub const DIALOG_PAGE: usize = 100;
/// Upper bound for cached conversations.
pub const DIALOG_CAP: usize = 1_000;
const MEDIA_MESSAGE_CAP: usize = 1_000;
static PROXY_BRIDGE: OnceCell<()> = OnceCell::const_new();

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
    reads: Arc<Mutex<HashMap<ChatId, i32>>>,
    media_messages: Arc<Mutex<MediaMessageCache>>,
    media_inflight: Arc<Mutex<HashSet<(ChatId, MsgId)>>>,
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
    pub async fn connect(api_id: i32, api_hash: &str, session_path: &Path) -> Result<Self> {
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
        let reads: Arc<Mutex<HashMap<ChatId, i32>>> = Arc::new(Mutex::new(HashMap::new()));

        Ok(Self {
            client,
            auth,
            peers,
            reads,
            media_messages: Arc::new(Mutex::new(MediaMessageCache::default())),
            media_inflight: Arc::new(Mutex::new(HashSet::new())),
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
        let self_id = *self.self_id.read().await;
        self.update_tasks.lock().await.spawn(async move {
            let stream = async move { updates::stream_once(client, raw, &core_tx).await };
            let forward = async {
                while let Some(event) = core_rx.recv().await {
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
        });
    }

    /// Receiver for app-level live events.
    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    /// True when the persisted session is already authorized.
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

    async fn remember(&self, info: &DialogInfo) {
        let id = chat_id(info.peer.id);
        self.peers.lock().await.insert(id, info.peer);
        self.reads.lock().await.insert(id, info.read_outbox_max_id);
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
}

/// Stable numeric id for a peer reference.
pub fn chat_id(peer: PeerId) -> ChatId {
    peer.bot_api_dialog_id()
        .unwrap_or_else(|| peer.bot_api_dialog_id_unchecked())
}

fn map_kind(kind: DialogKind) -> ChatKind {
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
                color: 0x6ab3f3,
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
        color: 0x5288c1,
        avatar,
        title,
        kind: map_kind(info.kind),
        is_contact: info.kind == DialogKind::Contact,
        is_bot: info.kind == DialogKind::Bot,
        preview,
        date: i64::from(info.date_ts),
        unread: u32::try_from(info.unread_count.max(0)).unwrap_or(u32::MAX),
        pinned: info.is_pinned,
        muted: info.muted,
        archived: info.is_archived,
        unread_mark: info.unread_mark,
        online: false,
        draft: String::new(),
        folders: vec![0],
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
    Message {
        id: i64::from(info.id),
        chat_id: chat,
        sender_id: info.sender.map(chat_id).unwrap_or(chat),
        sender_name: if outgoing {
            "Me".into()
        } else {
            info.sender_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| "Unknown sender".into())
        },
        sender_color: 0x6ab3f3,
        text: info.text,
        date: i64::from(info.date),
        outgoing,
        state,
        reply: None,
        media: info.media.map(|media| match media.kind {
            CoreMediaKind::Photo => MediaKind::Photo,
            CoreMediaKind::Sticker => MediaKind::Sticker,
        }),
        media_dimensions,
        media_path: info.media_path,
        edited: false,
        random_id: info.random_id,
    }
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
    let id_of = |peer: PeerId| -> ChatId {
        peer.bot_api_dialog_id()
            .unwrap_or_else(|| peer.bot_api_dialog_id_unchecked())
    };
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
        let mut iter = client::new_dialog_iter(&self.client);
        let mut chats = Vec::new();
        for _ in 0..(DIALOG_CAP / DIALOG_PAGE) {
            let page = client::list_dialogs(&self.client, &mut iter, DIALOG_PAGE).await?;
            for info in page.dialogs {
                self.remember(&info).await;
                chats.push(map_chat(info));
            }
            if page.exhausted || chats.len() >= DIALOG_CAP {
                break;
            }
        }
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
        let history = client::get_history(&self.client, &peer, read, limit, offset).await?;
        {
            let mut cached = self.media_messages.lock().await;
            for (message_id, message) in &history.downloads {
                cached.insert((chat_id, i64::from(*message_id)), message.clone());
            }
        }
        let self_id = *self.self_id.read().await;
        Ok(history
            .messages
            .into_iter()
            .map(|message| map_message(message, chat_id, self_id))
            .collect())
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
            if !self.media_inflight.lock().await.insert(key) {
                continue;
            }

            let client = self.client.clone();
            let cache_dir = cache_dir.clone();
            let live = self.live.clone();
            let inflight = Arc::clone(&self.media_inflight);
            self.update_tasks.lock().await.spawn(async move {
                match message.download_preview(&client, &cache_dir).await {
                    Ok(path) => {
                        if live
                            .send(LiveEvent::MediaReady {
                                chat_id,
                                message_id,
                                path,
                            })
                            .is_err()
                        {
                            tracing::debug!(chat_id, message_id, "media update has no listeners");
                        }
                    }
                    Err(error) => {
                        tracing::warn!(chat_id, message_id, %error, "media preview failed");
                    }
                }
                inflight.lock().await.remove(&key);
            });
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
            date: i64::from(
                ack.date
                    .unwrap_or_else(|| chrono::Utc::now().timestamp() as i32),
            ),
        })
    }

    async fn edit(&self, chat_id: ChatId, id: MsgId, text: String) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::edit_message(&self.client, &peer, i32::try_from(id)?, &text).await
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

    async fn read(&self, chat_id: ChatId, _id: MsgId) -> Result<()> {
        self.guard_write()?;
        let peer = self.peer(chat_id).await?;
        tg_core::tg::actions::mark_as_read(&self.client, &peer).await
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
            color: 0x5288c1,
            online: matches!(
                info.presence,
                tg_core::tg::profile::Presence::OnlineUntil(_)
            ),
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

    async fn sign_out(&self) -> Result<()> {
        self.guard_write()?;
        self.client
            .sign_out()
            .await
            .map(|_| ())
            .context("sign out of Telegram")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_message_keeps_the_real_sender_name() {
        let info = CoreMessage {
            text: "hello".into(),
            rich_text: "hello".into(),
            is_outgoing: false,
            sender: Some(PeerId::user(42).expect("valid user id")),
            sender_name: Some("Ada Lovelace".into()),
            date: 10,
            date_label: "10:10".into(),
            id: 7,
            random_id: 0,
            reply_to: None,
            failed: false,
            sent_at_ms: 0,
            is_read: true,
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

    fn message_info(is_outgoing: bool, sender: PeerId) -> CoreMessage {
        CoreMessage {
            text: "hello".into(),
            rich_text: "hello".into(),
            is_outgoing,
            sender: Some(sender),
            sender_name: Some("Test sender".into()),
            date: 10,
            date_label: "10:10".into(),
            id: 7,
            random_id: 0,
            reply_to: None,
            failed: false,
            sent_at_ms: 0,
            is_read: true,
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
