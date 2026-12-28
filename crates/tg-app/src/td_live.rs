//! `TDLib` update translation: live app events and file-download completion.
//!
//! [`LiveBridge`] subscribes to the client's update fan-out, keeps the small
//! shared state the [`crate::td_real::TdTg`] methods need (pending downloads and
//! chat folders) and republishes what the worker understands as
//! [`LiveEvent`]s. Downloads become `MediaReady`, `FullPhotoReady` or
//! `AvatarReady` once `TDLib` reports the file as locally complete.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use td_core::TdClient;
use tdlib_rs::enums::{ConnectionState, Update};
use tokio::sync::{broadcast, Mutex};

use crate::client::LiveEvent;
use crate::model::{AvatarTarget, ChatId, Message, MsgId, RasterImage};
use crate::td_real::{map_message, map_reactions};

/// Live-event broadcast capacity. Must absorb a full startup sync
/// burst (owner log 2026-12-13: 833 events skipped at 256 while the
/// worker was still bootstrapping); `LiveEvent::Resync` remains the
/// safety net for anything larger.
const LIVE_BUFFER: usize = 8192;

/// Map one `TDLib` chat list to the model list kind (folder ids already
/// offset into model space).
fn list_kind(list: &tdlib_rs::enums::ChatList) -> crate::model::ChatListKind {
    match list {
        tdlib_rs::enums::ChatList::Main => crate::model::ChatListKind::Main,
        tdlib_rs::enums::ChatList::Archive => crate::model::ChatListKind::Archive,
        tdlib_rs::enums::ChatList::Folder(folder) => crate::model::ChatListKind::Folder(
            crate::td_real::FOLDER_OFFSET + i64::from(folder.chat_folder_id),
        ),
    }
}

/// Map one `TDLib` `ChatPosition` payload into the plain patch the
/// worker applies (T20 redesign: no re-read of the chat).
fn position_patch(
    chat_id: ChatId,
    position: &tdlib_rs::types::ChatPosition,
) -> crate::model::ChatPositionPatch {
    crate::model::ChatPositionPatch {
        chat_id,
        list: list_kind(&position.list),
        order: position.order,
        pinned: position.is_pinned,
    }
}

/// Decoded long edge for a lightbox photo.
const LIGHTBOX_EDGE: u32 = 1440;

/// Decoded long edge for inline media previews (display slot ≈480 px).
const MEDIA_PREVIEW_EDGE: u32 = 720;

/// What a pending file download should become when `TDLib` completes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Download {
    Media { chat_id: ChatId, message_id: MsgId },
    FullPhoto { chat_id: ChatId, message_id: MsgId },
    Avatar(AvatarTarget),
}

/// Bounded buffer for a terminal send update that arrived before the
/// `sendMessage` response registered its local id (cap + TTL, oldest
/// evicted first).
const EARLY_ACK_CAP: usize = 64;
const EARLY_ACK_TTL: Duration = Duration::from_secs(10);

/// One buffered early acknowledgement.
struct EarlyAck {
    key: (ChatId, MsgId),
    result: SendResult,
    at: Instant,
}

#[derive(Debug, PartialEq, Eq)]
enum SendResult {
    Sent(Box<Message>),
    Failed(i32, String),
}

impl SendResult {
    fn event(self, random_id: i64) -> LiveEvent {
        match self {
            Self::Sent(mut message) => {
                message.random_id = random_id;
                LiveEvent::SendSucceeded(*message)
            }
            Self::Failed(code, error) => LiveEvent::SendFailed {
                random_id,
                code,
                error,
            },
        }
    }
}

/// One delivery per target, even when several starts race during scrolling.
struct Waiting {
    target: Download,
    starts: usize,
}

/// Requests registered by the adapter and consumed by the update loop.
#[derive(Default)]
pub struct Pending {
    files: HashMap<i32, VecDeque<Waiting>>,
    /// `TDLib` local message id -> the worker's optimistic random id, so
    /// `updateMessageSendSucceeded/Failed` can acknowledge the right row.
    acks: HashMap<(ChatId, MsgId), i64>,
    early_acks: VecDeque<EarlyAck>,
    // Keep bulk deletions from evicting buffered success/failure updates.
    early_deletes: VecDeque<((ChatId, MsgId), Instant)>,
}

impl Pending {
    /// Keep distinct preview rows and the latest lightbox and avatar requests.
    pub fn insert(&mut self, file_id: i32, download: Download) {
        let targets = self.files.entry(file_id).or_default();
        if let Some(waiting) = targets.iter_mut().find(|item| item.target == download) {
            waiting.starts = waiting.starts.saturating_add(1);
            return;
        }
        match download {
            Download::Media { .. } => {
                let is_preview = |item: &Waiting| matches!(item.target, Download::Media { .. });
                if targets.len() >= crate::state::HISTORY_CAP
                    && targets.iter().filter(|t| is_preview(t)).count() >= crate::state::HISTORY_CAP
                {
                    if let Some(oldest) = targets.iter().position(is_preview) {
                        targets.remove(oldest);
                    }
                }
            }
            Download::Avatar(_) => {
                targets.retain(|item| !matches!(item.target, Download::Avatar(_)))
            }
            Download::FullPhoto { .. } => {
                targets.retain(|item| !matches!(item.target, Download::FullPhoto { .. }))
            }
        }
        targets.push_back(Waiting {
            target: download,
            starts: 1,
        });
    }

    /// Roll back a failed start without dropping other rows waiting for this file.
    pub(crate) fn remove(&mut self, file_id: i32, target: Download) {
        let Some(targets) = self.files.get_mut(&file_id) else {
            return;
        };
        targets.retain_mut(|item| {
            if item.target == target {
                item.starts -= 1;
            }
            item.starts > 0
        });
        if targets.is_empty() {
            self.files.remove(&file_id);
        }
    }

    /// Consume one pending target for this file.
    pub fn take(&mut self, file_id: i32) -> Option<Download> {
        let targets = self.files.get_mut(&file_id)?;
        let target = targets.pop_front().map(|item| item.target);
        if targets.is_empty() {
            self.files.remove(&file_id);
        }
        target
    }

    fn take_all(&mut self, file_id: i32) -> VecDeque<Download> {
        self.files
            .remove(&file_id)
            .unwrap_or_default()
            .into_iter()
            .map(|item| item.target)
            .collect()
    }

    fn prune_early_acks(&mut self, now: Instant) {
        self.early_acks
            .retain(|ack| now.duration_since(ack.at) < EARLY_ACK_TTL);
    }

    /// Match or buffer under one lock so registration cannot slip between the two.
    fn complete(
        &mut self,
        key: (ChatId, MsgId),
        result: SendResult,
        now: Instant,
    ) -> Option<LiveEvent> {
        if let Some(random_id) = self.acks.remove(&key) {
            return Some(result.event(random_id));
        }
        self.prune_early_acks(now);
        self.early_acks.retain(|ack| ack.key != key);
        self.early_acks.push_back(EarlyAck {
            key,
            result,
            at: now,
        });
        while self.early_acks.len() > EARLY_ACK_CAP {
            self.early_acks.pop_front();
        }
        None
    }

    /// Remember which optimistic row a local `TDLib` message id belongs to.
    /// Returns the buffered acknowledgement when the success update won
    /// the race against this registration.
    fn register_ack(
        &mut self,
        key: (ChatId, MsgId),
        random_id: i64,
        now: Instant,
    ) -> Option<LiveEvent> {
        self.prune_early_acks(now);
        if let Some(position) = self.early_acks.iter().position(|ack| ack.key == key) {
            let early = self.early_acks.remove(position)?;
            return Some(early.result.event(random_id));
        }
        if self
            .early_deletes
            .iter()
            .any(|(deleted, at)| *deleted == key && now.duration_since(*at) < EARLY_ACK_TTL)
        {
            return Some(LiveEvent::SendRemoved {
                chat_id: key.0,
                random_id,
            });
        }
        self.acks.insert(key, random_id);
        None
    }
}

/// Live-event bridge shared by the `TDLib` adapter and the worker.
pub struct LiveBridge {
    connected: std::sync::atomic::AtomicBool,
    live: broadcast::Sender<LiveEvent>,
    pending: Arc<Mutex<Pending>>,
    folders: Arc<Mutex<Vec<tdlib_rs::types::ChatFolderInfo>>>,
    folders_ready: Arc<tokio::sync::Notify>,
    sender_names: Arc<Mutex<HashMap<i64, String>>>,
    /// Chat titles for typing indicators, fetched once per chat instead
    /// of one `get_chat` round-trip per typing update.
    typing_names: Arc<Mutex<HashMap<i64, String>>>,
}

impl Default for LiveBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveBridge {
    /// Create the bridge; nothing is subscribed until [`Self::spawn`].
    #[must_use]
    pub fn new() -> Self {
        let (live, _) = broadcast::channel(LIVE_BUFFER);
        Self {
            live,
            connected: Default::default(),
            pending: Arc::default(),
            folders: Arc::default(),
            folders_ready: Arc::default(),
            sender_names: Arc::default(),
            typing_names: Arc::default(),
        }
    }

    pub(crate) fn connected(&self) -> bool {
        self.connected.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn connection(&self, state: ConnectionState) {
        self.connected.store(
            matches!(state, ConnectionState::Ready),
            std::sync::atomic::Ordering::Relaxed,
        );
        self.emit(match state {
            ConnectionState::Ready => LiveEvent::Connected,
            ConnectionState::WaitingForNetwork => {
                LiveEvent::Disconnected("network unavailable".into())
            }
            ConnectionState::Connecting
            | ConnectionState::ConnectingToProxy
            | ConnectionState::Updating => LiveEvent::Connecting,
        });
    }

    /// Receiver for app-level live events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    /// Publish an event immediately (for files `TDLib` already has locally).
    pub fn emit(&self, event: LiveEvent) {
        let _ = self.live.send(event);
    }

    /// The shared pending-download map.
    #[must_use]
    pub fn pending(&self) -> Arc<Mutex<Pending>> {
        Arc::clone(&self.pending)
    }

    /// Map a `TDLib` local message id to the worker's optimistic random id,
    /// registered when the `sendMessage` response comes back.
    pub async fn register_ack(&self, chat_id: ChatId, local_id: i64, random_id: i64) {
        // Publish the alias before either a buffered or concurrent ACK can escape.
        self.emit(LiveEvent::SendRegistered {
            chat_id,
            local_id,
            random_id,
        });
        let early =
            self.pending
                .lock()
                .await
                .register_ack((chat_id, local_id), random_id, Instant::now());
        if let Some(event) = early {
            self.emit(event);
        }
    }

    async fn complete_send(&self, chat_id: ChatId, local_id: MsgId, result: SendResult) {
        let event = self
            .pending
            .lock()
            .await
            .complete((chat_id, local_id), result, Instant::now());
        if let Some(event) = event {
            self.emit(event);
        }
    }

    async fn deleted(&self, chat_id: ChatId, ids: Vec<MsgId>) {
        // TDLib may report an irrecoverable send failure only as a deletion.
        let mut removed = Vec::new();
        let mut pending = self.pending.lock().await;
        let now = Instant::now();
        for &id in &ids {
            let key = (chat_id, id);
            if let Some(random_id) = pending.acks.remove(&key) {
                removed.push(random_id);
            } else {
                if pending.early_deletes.len() == EARLY_ACK_CAP {
                    pending.early_deletes.pop_front();
                }
                pending.early_deletes.push_back((key, now));
            }
        }
        drop(pending);
        self.emit(LiveEvent::Deleted {
            scope: crate::model::DeleteScope::Chat(chat_id),
            ids,
        });
        for random_id in removed {
            self.emit(LiveEvent::SendRemoved { chat_id, random_id });
        }
    }

    /// Chat folder summaries from the latest `updateChatFolders`.
    ///
    /// `TDLib` announces folders asynchronously after login, so wait briefly for
    /// the first announcement; an empty list falls back to All/Archived only.
    pub async fn folder_infos(
        &self,
        wait: std::time::Duration,
    ) -> Vec<tdlib_rs::types::ChatFolderInfo> {
        // Block-scoped: a guard in an `if` condition lives for the whole
        // block (edition 2021), which would hold the folders lock across
        // the wait and stall the bridge loop's ChatFolders handler.
        let empty = { self.folders.lock().await.is_empty() };
        if empty {
            let _ = tokio::time::timeout(wait, self.folders_ready.notified()).await;
        }
        self.folders.lock().await.clone()
    }

    /// Instant snapshot of the known folder infos (no waiting), for
    /// callers that only need the lists already announced.
    pub async fn folder_infos_snapshot(&self) -> Vec<tdlib_rs::types::ChatFolderInfo> {
        self.folders.lock().await.clone()
    }

    /// Forward updates from `client` into live events until the stream closes.
    ///
    /// The subscription is taken synchronously, before the forwarding
    /// task is spawned: the td-core broadcast has no replay, so a
    /// subscribe deferred into the task could miss the
    /// `updateChatFolders` burst sent right after authorization on a
    /// fast session restore — custom folders then never appeared in
    /// the rail until the next folder change (owner report).
    pub fn spawn(self: &Arc<Self>, client: &TdClient) {
        let bridge = Arc::clone(self);
        let client = client.clone();
        let mut updates = client.subscribe();
        tokio::spawn(async move {
            loop {
                match updates.recv().await {
                    Ok(update) => bridge.handle(update, &client).await,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        // Updates were dropped below the worker's own
                        // broadcast layer, so the worker cannot see this
                        // lag itself. Say so explicitly: it resyncs
                        // dialogs/folders/open chat from the client.
                        tracing::warn!(skipped, "TDLib update stream lagged; requesting resync");
                        bridge.emit(LiveEvent::Resync);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        // Stream closed (forwarding thread died or client
                        // dropped): surface it instead of freezing
                        // silently in "online".
                        bridge.emit(LiveEvent::Disconnected("update stream ended".into()));
                        break;
                    }
                }
            }
        });
    }

    async fn handle(self: &Arc<Self>, update: Update, client: &TdClient) {
        match update {
            Update::NewMessage(update) => {
                // The optimistic row owns this send until a terminal update arrives.
                if update.message.is_outgoing && update.message.sending_state.is_some() {
                    return;
                }
                // Off-loop: sender-name resolution can cost an RPC on a
                // cache miss, and the bridge loop must keep draining
                // td-core during a sync burst or the transport buffer
                // overflows (owner log 2026-12-13). Feed order is by
                // message id in State; order and previews are set by
                // the position/last-message events flowing behind this.
                let bridge = Arc::clone(self);
                let client = client.clone();
                let names = Arc::clone(&self.sender_names);
                let message = map_message(&update.message);
                tokio::spawn(async move {
                    let message = Box::pin(named(message, &client, &names)).await;
                    bridge.emit(LiveEvent::FeedMessage(message));
                });
            }
            Update::MessageContent(update) => {
                self.spawn_edited(update.chat_id, update.message_id, client);
            }
            Update::MessageEdited(update) => {
                self.spawn_edited(update.chat_id, update.message_id, client);
            }
            Update::DeleteMessages(update) => {
                if update.from_cache {
                    return;
                }
                self.deleted(update.chat_id, update.message_ids).await;
            }
            Update::ChatReadOutbox(update) => {
                self.emit(LiveEvent::Read {
                    chat_id: update.chat_id,
                    id: update.last_read_outbox_message_id,
                });
            }
            Update::MessageInteractionInfo(update) => {
                // TDLib has no dedicated views update in this schema:
                // view counters ride along in the interaction info, the
                // same payload that carries reaction totals.
                if let Some(views) = update.interaction_info.as_ref().map(|info| info.view_count) {
                    self.emit(LiveEvent::MessageViews {
                        chat_id: update.chat_id,
                        message_id: update.message_id,
                        views: i64::from(views),
                    });
                }
                let reactions = update
                    .interaction_info
                    .and_then(|info| info.reactions)
                    .map(|reactions| map_reactions(&reactions))
                    .unwrap_or_default();
                self.emit(LiveEvent::Reactions {
                    chat_id: update.chat_id,
                    message_id: update.message_id,
                    reactions,
                });
            }
            Update::ChatAction(update) => {
                if !matches!(update.action, tdlib_rs::enums::ChatAction::Typing) {
                    return;
                }
                // Title lookup is cached (block-scoped lock, see `named`):
                // typing updates repeat for seconds and must not each
                // cost a get_chat round-trip on the bridge loop.
                let cached = { self.typing_names.lock().await.get(&update.chat_id).cloned() };
                if let Some(name) = cached {
                    self.emit(LiveEvent::Typing {
                        chat_id: update.chat_id,
                        name,
                    });
                } else {
                    let bridge = Arc::clone(self);
                    let client = client.clone();
                    let chat_id = update.chat_id;
                    tokio::spawn(async move {
                        let name = match td_core::call(tdlib_rs::functions::get_chat(
                            chat_id,
                            client.id(),
                        ))
                        .await
                        {
                            Ok(tdlib_rs::enums::Chat::Chat(chat)) => chat.title,
                            _ => "Peer".into(),
                        };
                        {
                            let mut cache = bridge.typing_names.lock().await;
                            if cache.len() >= 512 {
                                cache.clear();
                            }
                            cache.insert(chat_id, name.clone());
                        }
                        bridge.emit(LiveEvent::Typing { chat_id, name });
                    });
                }
            }
            Update::UserStatus(update) => {
                self.emit(LiveEvent::Presence {
                    chat_id: update.user_id,
                    online: matches!(update.status, tdlib_rs::enums::UserStatus::Online(_)),
                });
            }
            Update::ConnectionState(update) => self.connection(update.state),
            Update::MessageSendSucceeded(update) => {
                self.complete_send(
                    update.message.chat_id,
                    update.old_message_id,
                    SendResult::Sent(Box::new(map_message(&update.message))),
                )
                .await;
            }
            Update::MessageSendFailed(update) => {
                self.complete_send(
                    update.message.chat_id,
                    update.old_message_id,
                    SendResult::Failed(update.error.code, update.error.message),
                )
                .await;
            }
            Update::ChatPosition(update) => {
                self.emit(LiveEvent::ChatPosition(position_patch(
                    update.chat_id,
                    &update.position,
                )));
            }
            Update::ChatLastMessage(update) => {
                // The event carries both the new last message and the
                // chat's positions: apply them as sent (T20 redesign)
                // instead of re-reading the chat mid-sync.
                let positions: Vec<crate::model::ChatPositionPatch> = update
                    .positions
                    .iter()
                    .map(|position| position_patch(update.chat_id, position))
                    .collect();
                match &update.last_message {
                    Some(last) => {
                        let mapped = map_message(last);
                        let preview = match mapped.media {
                            Some(kind) => crate::model::Preview::Media {
                                kind,
                                caption: mapped.text.clone(),
                            },
                            None => crate::model::Preview::Text(mapped.text.clone()),
                        };
                        self.emit(LiveEvent::ChatLastMessage {
                            chat_id: update.chat_id,
                            preview,
                            date: mapped.date,
                            preview_outgoing: mapped.outgoing,
                            positions,
                        });
                    }
                    None => {
                        self.emit(LiveEvent::ChatLastMessage {
                            chat_id: update.chat_id,
                            preview: crate::model::Preview::Empty,
                            date: 0,
                            preview_outgoing: false,
                            positions,
                        });
                    }
                }
            }
            Update::ChatReadInbox(update) => {
                self.emit(LiveEvent::ChatReadInbox {
                    chat_id: update.chat_id,
                    unread_count: u32::try_from(update.unread_count.max(0)).unwrap_or(u32::MAX),
                });
            }
            Update::NewChat(update) => {
                self.emit(LiveEvent::NewChat(crate::td_real::map_chat(&update.chat)));
            }
            Update::ChatAddedToList(update) => {
                self.emit(LiveEvent::ChatListMembership {
                    chat_id: update.chat_id,
                    list: list_kind(&update.chat_list),
                    added: true,
                });
            }
            Update::ChatRemovedFromList(update) => {
                self.emit(LiveEvent::ChatListMembership {
                    chat_id: update.chat_id,
                    list: list_kind(&update.chat_list),
                    added: false,
                });
            }
            Update::Unknown(_) => {
                // Drift-tolerant catch-all (lib-session-1): count at
                // debug only — payload stays unlogged.
                tracing::debug!("unknown TDLib update discarded");
            }
            Update::File(update) => {
                // Off-loop: finishing a photo/avatar awaits a raster
                // decode, which must not stall the bridge loop.
                let bridge = Arc::clone(self);
                let file = update.file;
                tokio::spawn(async move {
                    bridge.file(file).await;
                });
            }
            Update::ChatFolders(update) => {
                *self.folders.lock().await = update.chat_folders.clone();
                self.folders_ready.notify_one();
                // Folder definitions can arrive or change long after the
                // bootstrap fetch; republish the full list so membership
                // (including manually placed chats) is recomputed live.
                // The fetch runs off-loop with bounded concurrency so a
                // folder burst cannot stall later live updates.
                let bridge = Arc::clone(self);
                let client = client.clone();
                let infos = update.chat_folders;
                tokio::spawn(async move {
                    let folders = crate::td_real::fetch_folders(infos, &client).await;
                    bridge.emit(LiveEvent::Folders(folders));
                });
            }
            _ => {}
        }
    }

    /// Fire-and-forget edited-message refetch, off the bridge loop.
    fn spawn_edited(self: &Arc<Self>, chat_id: ChatId, message_id: MsgId, client: &TdClient) {
        let bridge = Arc::clone(self);
        let client = client.clone();
        tokio::spawn(async move {
            bridge.emit_edited(chat_id, message_id, &client).await;
        });
    }

    /// Re-read one edited message and forward its new snapshot.
    async fn emit_edited(&self, chat_id: ChatId, message_id: MsgId, client: &TdClient) {
        let message = match td_core::call(tdlib_rs::functions::get_message(
            chat_id,
            message_id,
            client.id(),
        ))
        .await
        {
            Ok(tdlib_rs::enums::Message::Message(message)) => message,
            Err(error) => {
                tracing::warn!(class = error_class(&error), "edited message fetch failed");
                return;
            }
        };
        let message = Box::pin(named(map_message(&message), client, &self.sender_names)).await;
        self.emit(LiveEvent::Edited(message));
    }

    /// Track a requested file; deliver it now when `TDLib` already has it.
    pub async fn expect(self: &Arc<Self>, file: &tdlib_rs::types::File, download: Download) {
        self.pending.lock().await.insert(file.id, download);
        self.complete_download(file).await;
    }

    /// A fast update may already have consumed the registered targets.
    pub(crate) async fn complete_download(self: &Arc<Self>, file: &tdlib_rs::types::File) {
        if file.local.is_downloading_completed && !file.local.path.is_empty() {
            let path = PathBuf::from(&file.local.path);
            self.finish(file.id, path).await;
        }
    }

    async fn file(self: &Arc<Self>, file: tdlib_rs::types::File) {
        let local = &file.local;
        if local.is_downloading_completed {
            self.complete_download(&file).await;
        } else if !local.is_downloading_active && !local.path.is_empty() {
            // The download stopped without completing; report only what the
            // worker can act on.
            let targets = self.pending.lock().await.take_all(file.id);
            for target in targets {
                if let Download::Media {
                    chat_id,
                    message_id,
                } = target
                {
                    self.emit(LiveEvent::MediaFailed {
                        chat_id,
                        message_id,
                    });
                }
                if let Download::FullPhoto {
                    chat_id,
                    message_id,
                } = target
                {
                    self.emit(LiveEvent::FullPhotoFailed {
                        chat_id,
                        message_id,
                        error: "photo download failed".into(),
                    });
                }
            }
        }
    }

    /// Claim the entire batch before decoding. Later completions see no targets.
    async fn finish(self: &Arc<Self>, file_id: i32, path: PathBuf) {
        let targets = self.pending.lock().await.take_all(file_id);
        if targets.is_empty() {
            return;
        }
        let bridge = Arc::clone(self);
        tokio::spawn(async move {
            bridge.deliver(targets, path).await;
        });
    }

    async fn deliver(&self, targets: VecDeque<Download>, path: PathBuf) {
        // Only verified rasters reach the renderer. Non-images keep their path
        // for the external player. All preview rows share a single decode.
        let preview = if targets.iter().any(|t| matches!(t, Download::Media { .. })) {
            tg_core::tg::pixels::load(path.clone(), MEDIA_PREVIEW_EDGE)
                .await
                .ok()
                .map(|pixels| Arc::new(raster(pixels)))
        } else {
            None
        };
        for target in targets {
            match target {
                Download::Media {
                    chat_id,
                    message_id,
                } => self.emit(LiveEvent::MediaReady {
                    chat_id,
                    message_id,
                    path: path.clone(),
                    image: preview.clone(),
                }),
                Download::FullPhoto {
                    chat_id,
                    message_id,
                } => match tg_core::tg::pixels::load(path.clone(), LIGHTBOX_EDGE).await {
                    Ok(pixels) => self.emit(LiveEvent::FullPhotoReady {
                        chat_id,
                        message_id,
                        image: Arc::new(raster(pixels)),
                    }),
                    Err(error) => self.emit(LiveEvent::FullPhotoFailed {
                        chat_id,
                        message_id,
                        error: format!("{error:#}"),
                    }),
                },
                Download::Avatar(target) => {
                    let edge = tg_core::tg::pixels::AVATAR_EDGE;
                    if let Ok(pixels) = tg_core::tg::pixels::load(path.clone(), edge).await {
                        self.emit(LiveEvent::AvatarReady {
                            target,
                            image: Arc::new(raster(pixels)),
                        });
                    }
                }
            }
        }
    }
}

/// Coarse error class for logs from detached fetch tasks: the `TDLib`
/// code when available, never the free-form message (which can carry
/// paths or peer data).
pub(crate) fn error_class(error: &anyhow::Error) -> String {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<td_core::TdError>())
        .map_or_else(|| "other".to_owned(), |td| format!("tdlib_{}", td.code))
}

/// Convert decoded pixels into the UI's shared RGBA snapshot.
fn raster(pixels: tg_core::tg::pixels::Pixels) -> RasterImage {
    RasterImage {
        width: pixels.width,
        height: pixels.height,
        rgba: Arc::from(pixels.bytes),
    }
}

/// Fill a live message's sender name, which `TDLib` does not include.
/// Names are cached: the bridge loop is sequential, so resolving the same
/// sender on every live message would stall all later updates behind RPCs.
async fn named(
    mut message: crate::model::Message,
    client: &TdClient,
    cache: &Arc<Mutex<HashMap<i64, String>>>,
) -> crate::model::Message {
    if !message.outgoing && message.sender_name.is_empty() {
        // Block-scoped lookup: a guard held in an `if let` scrutinee lives
        // for the whole statement (edition 2021) and would self-deadlock
        // the insert lock in the else branch on a cache miss.
        let cached = { cache.lock().await.get(&message.sender_id).cloned() };
        if let Some(name) = cached {
            message.sender_name = name;
        } else {
            let name = crate::td_real::resolve_sender(message.sender_id, client).await;
            let mut cache = cache.lock().await;
            if cache.len() >= 512 {
                cache.clear();
            }
            cache.insert(message.sender_id, name.clone());
            message.sender_name = name;
        }
    }
    // Unresolved reply placeholders (no quote/content in TDLib's payload)
    // fetch the original so the quote shows its real sender and text.
    let reply_id = message
        .reply
        .as_ref()
        .filter(|reply| reply.sender == "Message" && reply.snippet == "Original message")
        .map(|reply| reply.id);
    if let Some(reply_id) = reply_id {
        if let Ok(tdlib_rs::enums::Message::Message(original)) = td_core::call(
            tdlib_rs::functions::get_message(message.chat_id, reply_id, client.id()),
        )
        .await
        {
            let mut original = map_message(&original);
            if !original.outgoing && original.sender_name.is_empty() {
                original.sender_name =
                    crate::td_real::resolve_sender(original.sender_id, client).await;
            }
            message.reply = Some(crate::model::Reply::from_message(&original));
        }
    }
    message
}

#[cfg(test)]
mod tests {
    use super::{Download, LiveEvent, Pending, SendResult};

    fn sent(id: i64, date: i32) -> SendResult {
        let mut raw = crate::td_real::wire_message();
        raw.chat_id = 1;
        raw.id = id;
        raw.date = date;
        raw.is_outgoing = true;
        SendResult::Sent(Box::new(super::map_message(&raw)))
    }

    #[test]
    fn only_ready_confirms_a_connection() {
        use super::ConnectionState;
        let bridge = super::LiveBridge::new();
        let mut events = bridge.subscribe();
        bridge.connection(ConnectionState::Ready);
        assert!(bridge.connected());
        assert!(matches!(events.try_recv(), Ok(LiveEvent::Connected)));
        bridge.connection(ConnectionState::ConnectingToProxy);
        assert!(!bridge.connected());
        assert!(matches!(events.try_recv(), Ok(LiveEvent::Connecting)));
        bridge.connection(ConnectionState::WaitingForNetwork);
        assert!(matches!(events.try_recv(), Ok(LiveEvent::Disconnected(_))));
    }

    #[test]
    fn error_classes_hide_free_text() {
        let td = super::error_class(&anyhow::Error::new(td_core::TdError {
            code: 400,
            message: "secret path C:\\Users\\zam\\x".into(),
        }));
        assert_eq!(td, "tdlib_400");
        assert!(!td.contains("secret"), "{td}");

        let other = super::error_class(&anyhow::anyhow!("C:\\Users\\zam\\x"));
        assert_eq!(other, "other");
    }

    #[test]
    fn position_payloads_map_to_patches_without_a_refetch() {
        // T20 redesign: the update payload itself is the source of
        // truth (order/pin/list), mapped purely — no getChat round-trip
        // that could read a mid-sync snapshot.
        let patch = super::position_patch(
            42,
            &tdlib_rs::types::ChatPosition {
                list: tdlib_rs::enums::ChatList::Folder(tdlib_rs::types::ChatListFolder {
                    chat_folder_id: 3,
                }),
                order: 777,
                is_pinned: true,
                source: None,
            },
        );
        assert_eq!(patch.chat_id, 42);
        assert_eq!(
            patch.list,
            crate::model::ChatListKind::Folder(crate::td_real::FOLDER_OFFSET + 3)
        );
        assert_eq!(patch.order, 777);
        assert!(patch.pinned);

        let archive = super::position_patch(
            42,
            &tdlib_rs::types::ChatPosition {
                list: tdlib_rs::enums::ChatList::Archive,
                order: 0,
                is_pinned: false,
                source: None,
            },
        );
        assert_eq!(archive.list, crate::model::ChatListKind::Archive);
        assert_eq!(archive.order, 0, "zero means removed from that list");
    }

    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn live_buffer_covers_a_startup_sync_burst() {
        // Owner log: 833 events skipped at capacity 256 while the
        // worker was still in bootstrap. The buffer must absorb a
        // full sync burst; Resync remains the safety net, not the
        // normal path.
        assert!(super::LIVE_BUFFER >= 8192, "buffer {}", super::LIVE_BUFFER);
    }

    #[test]
    fn a_pending_ack_is_consumed_once() {
        let mut pending = Pending::default();
        let now = std::time::Instant::now();
        pending.register_ack((1, 4242), 77, now);
        pending.register_ack((2, 4242), 78, now);
        assert!(matches!(
            pending.complete((1, 4242), sent(1, 2), now),
            Some(LiveEvent::SendSucceeded(row)) if (row.random_id, row.id, row.date) == (77, 1, 2)
        ));
        assert_eq!(pending.complete((1, 4242), sent(1, 2), now), None);
        assert_eq!(
            pending.complete((2, 4242), SendResult::Failed(400, "failed".into()), now),
            Some(LiveEvent::SendFailed {
                random_id: 78,
                code: 400,
                error: "failed".into()
            })
        );
    }

    #[tokio::test]
    async fn outgoing_local_deletion_instead_of_failure_retires_the_pending_send() {
        use crate::{mock::MockTg, State, UserAction, Worker};
        use tokio::sync::mpsc;

        for early in [true, false] {
            let bridge = super::LiveBridge::new();
            let mock = MockTg::new();
            let (gate, mut started) = mock.hold_sends();
            let (actions, rx) = mpsc::unbounded_channel();
            let (out, mut deltas) = mpsc::unbounded_channel();
            let mut worker = Worker::new(mock, bridge.subscribe(), rx, out);
            actions
                .send(UserAction::Send {
                    chat: 13,
                    text: "fixture".into(),
                    reply_to: None,
                })
                .expect("send");
            let task = tokio::spawn(async move { worker.run().await });
            let mut ui = State::new();
            tokio::time::timeout(super::Duration::from_secs(2), async {
                started.recv().await.expect("send started");
                while !ui.messages.contains_key(&13) {
                    ui.apply(deltas.recv().await.expect("optimistic row"));
                }
                let token = ui.messages[&13][0].random_id;
                if early {
                    bridge.deleted(13, vec![42]).await;
                }
                bridge.register_ack(13, 42, token).await;
                if !early {
                    bridge.deleted(13, vec![42]).await;
                }
                bridge.emit(LiveEvent::Connected);
                loop {
                    let delta = deltas.recv().await.expect("delete and barrier");
                    let done = matches!(delta, crate::Delta::Status(crate::delta::Status::Online));
                    ui.apply(delta);
                    if done {
                        break;
                    }
                }
            })
            .await
            .expect("worker made progress");
            drop(actions);
            task.await.expect("worker stopped");
            gate.close();
            assert!(ui.messages[&13].is_empty(), "stuck sending; early={early}");
            assert!(bridge.pending.lock().await.acks.is_empty());
        }
    }

    #[tokio::test]
    async fn outgoing_pending_history_during_resync_leaves_one_row_after_early_ack() {
        use crate::{
            delta::Status, mock::MockTg, model::SendState, Delta, State, UserAction, Worker,
        };
        use tokio::sync::mpsc;

        let mut raw = crate::td_real::wire_message();
        raw.is_channel_post = false;
        raw.author_signature.clear();
        raw.is_outgoing = true;
        raw.id = (1 << 20) + 1; // TDLib YetUnsent, distinct from the negative UI id.
        raw.sending_state = Some(tdlib_rs::enums::MessageSendingState::Pending(
            tdlib_rs::types::MessageSendingStatePending { sending_id: 0 },
        ));
        let pending = super::map_message(&raw);
        let chat = pending.chat_id;
        let server_id = 2 << 20;
        let local_id = raw.id;
        raw.id = server_id;
        raw.date = 2;
        raw.sending_state = None;
        let tdlib_rs::enums::MessageContent::MessageText(text) = &mut raw.content else {
            panic!("expected text fixture");
        };
        text.text.text = "confirmed by server".into();
        let mock = MockTg::new();
        let (gate, mut started) = mock.hold_sends();
        let bridge = super::LiveBridge::new();
        let (actions, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), bridge.subscribe(), rx, out);
        actions.send(UserAction::SelectChat(chat)).expect("select");
        actions
            .send(UserAction::Send {
                chat,
                text: pending.text.clone(),
                reply_to: None,
            })
            .expect("send");
        let task = tokio::spawn(async move { worker.run().await });

        let mut ui = State::new();
        let mut counts = Vec::new();
        tokio::time::timeout(super::Duration::from_secs(2), async {
            started.recv().await.expect("one send started");
            while ui.open_messages().is_empty() {
                ui.apply(deltas.recv().await.expect("optimistic row"));
            }
            let token = ui.open_messages()[0].random_id;
            assert_ne!(token, 0);
            mock.replace_history(chat, vec![pending]);
            bridge.emit(LiveEvent::Resync);
            // Success beats the sendMessage response. Registering its local id
            // releases the buffered ACK behind the history refresh.
            bridge
                .complete_send(
                    chat,
                    local_id,
                    SendResult::Sent(Box::new(super::map_message(&raw))),
                )
                .await;
            bridge.register_ack(chat, local_id, token).await;
            bridge.emit(LiveEvent::Connected);
            loop {
                let delta = deltas.recv().await.expect("resync and ack");
                let done = matches!(delta, Delta::Status(Status::Online));
                let history = matches!(delta, Delta::Messages { .. });
                ui.apply(delta);
                if history || done {
                    counts.push(ui.open_messages().len());
                }
                if done {
                    break;
                }
            }
        })
        .await
        .expect("bridge and worker made progress");
        drop(actions);
        task.await.expect("worker stopped");
        gate.close();
        assert!(started.try_recv().is_err(), "resync must not resend");
        assert!(ui
            .open_messages()
            .iter()
            .any(|row| row.id == server_id && row.state == SendState::Sent));
        assert_eq!(counts, [1, 1], "visible counts at Messages and after ACK");
        assert_eq!(ui.open_messages()[0].text, "confirmed by server");
    }

    #[test]
    fn a_failed_repeat_keeps_the_first_request_for_the_same_row() {
        let mut pending = Pending::default();
        let row = Download::Media {
            chat_id: 10,
            message_id: 20,
        };
        pending.insert(7, row);
        pending.insert(7, row);
        pending.remove(7, row);
        assert_eq!(pending.take(7), Some(row));
        assert!(pending.files.is_empty());
    }

    #[test]
    fn a_failed_start_removes_only_its_own_pending_target() {
        let mut pending = Pending::default();
        let failed = Download::Media {
            chat_id: 10,
            message_id: 20,
        };
        let other = Download::Media {
            chat_id: 10,
            message_id: 21,
        };
        pending.insert(7, failed);
        pending.insert(7, other);
        pending.insert(8, failed);
        pending.remove(7, failed);
        pending.remove(7, failed);
        assert_eq!(pending.take(7), Some(other));
        assert_eq!(pending.take(7), None);
        pending.remove(8, failed);
        assert!(pending.files.is_empty());
    }

    #[test]
    fn a_pending_download_is_consumed_once() {
        let mut pending = Pending::default();
        let target = Download::Media {
            chat_id: 10,
            message_id: 20,
        };

        pending.insert(7, target);

        assert_eq!(pending.take(7), Some(target));
        assert_eq!(pending.take(7), None);
    }

    #[tokio::test]
    async fn one_file_update_reaches_each_waiting_media_row_once() {
        use std::sync::Arc;

        let bridge = Arc::new(super::LiveBridge::new());
        let mut events = bridge.subscribe();
        // One sticker in two chats, plus a repeated scroll request.
        {
            let mut pending = bridge.pending.lock().await;
            for (chat_id, message_id) in [(10, 20), (10, 21), (10, 21), (11, 20)] {
                pending.insert(
                    7,
                    Download::Media {
                        chat_id,
                        message_id,
                    },
                );
            }
        }
        // Routing is format-independent; use a small checked-in raster.
        let file = tdlib_rs::types::File {
            id: 7,
            local: tdlib_rs::types::LocalFile {
                path: concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/app-icons/png/chat_input_attach.png"
                )
                .into(),
                is_downloading_completed: true,
                ..Default::default()
            },
            ..Default::default()
        };
        bridge.file(file.clone()).await;
        // A completed downloadFile response can follow updateFile.
        bridge.complete_download(&file).await;
        // The last decoder drops the final sender, so no sleep is needed.
        drop(bridge);
        let mut rows = Vec::new();
        let mut images = Vec::new();
        while let Ok(event) = events.recv().await {
            let LiveEvent::MediaReady {
                chat_id,
                message_id,
                image,
                ..
            } = event
            else {
                panic!("expected a media preview");
            };
            rows.push((chat_id, message_id));
            images.push(image.expect("fixture decoded"));
        }
        rows.sort_unstable();
        assert_eq!(rows, [(10, 20), (10, 21), (11, 20)]);
        assert!(
            images.iter().all(|image| Arc::ptr_eq(&images[0], image)),
            "share the decoded raster"
        );
    }

    #[tokio::test]
    async fn a_stopped_preview_still_reports_a_pending_full_photo_failure() {
        let bridge = std::sync::Arc::new(super::LiveBridge::new());
        let mut events = bridge.subscribe();
        {
            let mut pending = bridge.pending.lock().await;
            pending.insert(
                7,
                Download::FullPhoto {
                    chat_id: 10,
                    message_id: 20,
                },
            );
            pending.insert(
                7,
                Download::Media {
                    chat_id: 10,
                    message_id: 21,
                },
            );
        }
        bridge
            .file(tdlib_rs::types::File {
                id: 7,
                local: tdlib_rs::types::LocalFile {
                    path: "partial".into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .await;
        assert!(matches!(
            events.try_recv(),
            Ok(LiveEvent::FullPhotoFailed {
                chat_id: 10,
                message_id: 20,
                ..
            })
        ));
        assert_eq!(
            events.try_recv().ok(),
            Some(LiveEvent::MediaFailed {
                chat_id: 10,
                message_id: 21
            })
        );
        assert!(bridge.pending.lock().await.take(7).is_none());
    }

    #[test]
    fn a_preview_and_a_full_photo_can_wait_for_the_same_file() {
        let mut pending = Pending::default();
        let preview = Download::Media {
            chat_id: 10,
            message_id: 20,
        };
        let photo = Download::FullPhoto {
            chat_id: 10,
            message_id: 20,
        };
        pending.insert(7, preview);
        pending.insert(7, photo);
        assert_eq!(pending.take(7), Some(preview));
        assert_eq!(pending.take(7), Some(photo));
        assert_eq!(pending.take(7), None);
    }

    #[test]
    fn a_shared_file_keeps_at_most_one_history_window_of_previews() {
        let mut pending = Pending::default();
        let limit = i64::try_from(crate::state::HISTORY_CAP).unwrap();
        let target = |message_id| Download::Media {
            chat_id: 10,
            message_id,
        };
        for id in 1..=limit + 1 {
            pending.insert(7, target(id));
        }
        for id in 2..=limit + 1 {
            assert_eq!(pending.take(7), Some(target(id)));
        }
        assert_eq!(pending.take(7), None);
    }

    #[test]
    fn an_early_ack_is_consumed_when_the_id_registers_later() {
        // updateMessageSendSucceeded arrived before the sendMessage
        // response registered the local id: the buffered ack must be
        // handed to that registration instead of being dropped.
        let mut pending = Pending::default();
        pending.complete((1, 10), sent(50, 123), std::time::Instant::now());
        assert!(matches!(
            pending.register_ack((1, 10), 99, std::time::Instant::now()),
            Some(LiveEvent::SendSucceeded(row)) if (row.random_id, row.id, row.date) == (99, 50, 123)
        ));
        assert_eq!(
            pending.acks.get(&(1, 10)),
            None,
            "mapping was consumed, not stored"
        );

        pending.complete(
            (1, 11),
            SendResult::Failed(406, "fixture".into()),
            std::time::Instant::now(),
        );
        assert_eq!(
            pending.register_ack((1, 11), 98, std::time::Instant::now()),
            Some(LiveEvent::SendFailed {
                random_id: 98,
                code: 406,
                error: "fixture".into()
            })
        );
    }

    #[test]
    fn early_acks_expire_and_the_buffer_is_bounded() {
        let mut pending = Pending::default();
        let now = std::time::Instant::now();
        pending.complete(
            (1, 1),
            sent(100, 1),
            now - std::time::Duration::from_secs(11),
        );
        assert_eq!(
            pending.register_ack((1, 1), 99, now),
            None,
            "stale ack expired"
        );

        for id in 0..80 {
            pending.complete((1, 1000 + id), sent(2000 + id, 5), now);
        }
        assert_eq!(
            pending.register_ack((1, 1000), 77, now),
            None,
            "oldest evicted"
        );
        assert!(
            pending.register_ack((1, 1079), 78, now).is_some(),
            "newest retained"
        );
    }

    #[test]
    fn a_newer_request_replaces_the_older_one() {
        let mut pending = Pending::default();
        pending.insert(7, Download::Avatar(crate::model::AvatarTarget::Sender(1)));
        pending.insert(7, Download::Avatar(crate::model::AvatarTarget::Chat(2)));

        assert_eq!(
            pending.take(7),
            Some(Download::Avatar(crate::model::AvatarTarget::Chat(2)))
        );
    }
}
