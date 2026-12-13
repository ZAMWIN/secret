//! TDLib update translation: live app events and file-download completion.
//!
//! [`LiveBridge`] subscribes to the client's update fan-out, keeps the small
//! shared state the [`crate::td_real::TdTg`] methods need (pending downloads and
//! chat folders) and republishes what the worker understands as
//! [`LiveEvent`]s. Downloads become `MediaReady`, `FullPhotoReady` or
//! `AvatarReady` once TDLib reports the file as locally complete.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use td_core::TdClient;
use tdlib_rs::enums::{ConnectionState, Update};
use tokio::sync::{broadcast, Mutex};

use crate::client::LiveEvent;
use crate::model::{AvatarTarget, ChatId, MsgId, RasterImage};
use crate::td_real::{map_message, map_reactions};

/// Live-event broadcast capacity. Must absorb a full startup sync
/// burst (owner log 2026-12-13: 833 events skipped at 256 while the
/// worker was still bootstrapping); `LiveEvent::Resync` remains the
/// safety net for anything larger.
const LIVE_BUFFER: usize = 8192;

/// Per-chat coalescing for position/last-message upserts: at most one
/// fetch loop per chat; repeats during a fetch mark the chat dirty so
/// the loop fetches once more (freshest snapshot) instead of spawning
/// a task per update during a sync burst.
#[derive(Debug, Default)]
struct UpsertCoalescer {
    running: HashSet<ChatId>,
    dirty: HashSet<ChatId>,
}

impl UpsertCoalescer {
    /// True when the caller should start the fetch loop for this chat.
    fn request(&mut self, chat_id: ChatId) -> bool {
        if self.running.insert(chat_id) {
            true
        } else {
            self.dirty.insert(chat_id);
            false
        }
    }

    /// One fetch iteration finished. True when repeats arrived during
    /// it and the loop must fetch again; otherwise the chat leaves the
    /// running set.
    fn finish(&mut self, chat_id: ChatId) -> bool {
        if self.dirty.remove(&chat_id) {
            true
        } else {
            self.running.remove(&chat_id);
            false
        }
    }
}

/// Decoded long edge for a lightbox photo.
const LIGHTBOX_EDGE: u32 = 1440;

/// Decoded long edge for inline media previews (display slot ≈480 px).
const MEDIA_PREVIEW_EDGE: u32 = 720;

/// What a pending file download should become when TDLib completes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Download {
    Media { chat_id: ChatId, message_id: MsgId },
    FullPhoto { chat_id: ChatId, message_id: MsgId },
    Avatar(AvatarTarget),
}

/// Pending downloads keyed by TDLib file id.
///
/// Shared between the client methods, which register a request, and the
/// update loop, which consumes it when the file is complete.
/// Bounded buffer for a send-success update that arrived before the
/// `sendMessage` response registered its local id (cap + TTL, oldest
/// evicted first).
const EARLY_ACK_CAP: usize = 64;
const EARLY_ACK_TTL: Duration = Duration::from_secs(10);

/// One buffered early acknowledgement.
struct EarlyAck {
    old_id: i64,
    new_id: i64,
    date: i64,
    at: Instant,
}

#[derive(Default)]
pub struct Pending {
    files: HashMap<i32, Download>,
    /// TDLib local message id -> the worker's optimistic random id, so
    /// `updateMessageSendSucceeded/Failed` can acknowledge the right row.
    acks: HashMap<i64, i64>,
    early_acks: VecDeque<EarlyAck>,
}

impl Pending {
    /// Remember the target of a file id, replacing an older request.
    pub fn insert(&mut self, file_id: i32, download: Download) {
        self.files.insert(file_id, download);
    }

    /// Remove and return the target of a finished file id.
    pub fn take(&mut self, file_id: i32) -> Option<Download> {
        self.files.remove(&file_id)
    }

    fn prune_early_acks(&mut self, now: Instant) {
        self.early_acks
            .retain(|ack| now.duration_since(ack.at) < EARLY_ACK_TTL);
    }

    /// Buffer a send-success whose local id has not registered yet.
    pub fn record_early_ack(&mut self, old_id: i64, new_id: i64, date: i64, now: Instant) {
        self.prune_early_acks(now);
        if let Some(existing) = self.early_acks.iter_mut().find(|ack| ack.old_id == old_id) {
            existing.new_id = new_id;
            existing.date = date;
            existing.at = now;
            return;
        }
        self.early_acks.push_back(EarlyAck {
            old_id,
            new_id,
            date,
            at: now,
        });
        while self.early_acks.len() > EARLY_ACK_CAP {
            self.early_acks.pop_front();
        }
    }

    /// Remember which optimistic row a local TDLib message id belongs to.
    /// Returns the buffered acknowledgement when the success update won
    /// the race against this registration.
    pub fn register_ack(
        &mut self,
        local_id: i64,
        random_id: i64,
        now: Instant,
    ) -> Option<(i64, i64)> {
        self.prune_early_acks(now);
        if let Some(position) = self
            .early_acks
            .iter()
            .position(|ack| ack.old_id == local_id)
        {
            let early = self.early_acks.remove(position)?;
            return Some((early.new_id, early.date));
        }
        self.acks.insert(local_id, random_id);
        None
    }

    /// Remove and return the optimistic random id for a local message id.
    pub fn take_ack(&mut self, local_id: i64) -> Option<i64> {
        self.acks.remove(&local_id)
    }
}

/// Live-event bridge shared by the TDLib adapter and the worker.
pub struct LiveBridge {
    live: broadcast::Sender<LiveEvent>,
    pending: Arc<Mutex<Pending>>,
    folders: Arc<Mutex<Vec<tdlib_rs::types::ChatFolderInfo>>>,
    folders_ready: Arc<tokio::sync::Notify>,
    sender_names: Arc<Mutex<HashMap<i64, String>>>,
    /// Chat titles for typing indicators, fetched once per chat instead
    /// of one `get_chat` round-trip per typing update.
    typing_names: Arc<Mutex<HashMap<i64, String>>>,
    /// In-flight chat upsert loops (see `UpsertCoalescer`).
    upserts: Arc<std::sync::Mutex<UpsertCoalescer>>,
}

impl Default for LiveBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveBridge {
    /// Create the bridge; nothing is subscribed until [`Self::spawn`].
    pub fn new() -> Self {
        let (live, _) = broadcast::channel(LIVE_BUFFER);
        Self {
            live,
            pending: Arc::default(),
            folders: Arc::default(),
            folders_ready: Arc::default(),
            sender_names: Arc::default(),
            typing_names: Arc::default(),
            upserts: Arc::default(),
        }
    }

    /// Receiver for app-level live events.
    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    /// Publish an event immediately (for files TDLib already has locally).
    pub fn emit(&self, event: LiveEvent) {
        let _ = self.live.send(event);
    }

    /// The shared pending-download map.
    pub fn pending(&self) -> Arc<Mutex<Pending>> {
        Arc::clone(&self.pending)
    }

    /// Map a TDLib local message id to the worker's optimistic random id,
    /// registered when the `sendMessage` response comes back.
    pub async fn register_ack(&self, local_id: i64, random_id: i64) {
        let early = self
            .pending
            .lock()
            .await
            .register_ack(local_id, random_id, Instant::now());
        if let Some((new_id, date)) = early {
            self.emit(LiveEvent::Acknowledged {
                random_id,
                id: new_id,
                date,
            });
        }
    }

    /// Chat folder summaries from the latest `updateChatFolders`.
    ///
    /// TDLib announces folders asynchronously after login, so wait briefly for
    /// the first announcement; an empty list falls back to All/Archived only.
    pub async fn folder_infos(
        &self,
        wait: std::time::Duration,
    ) -> Vec<tdlib_rs::types::ChatFolderInfo> {
        if self.folders.lock().await.is_empty() {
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
            // [T20PROBE] temporary diagnosis counters; remove after the
            // production-freeze cause is pinned (grep T20PROBE).
            let mut seen: u64 = 0;
            loop {
                match updates.recv().await {
                    Ok(update) => {
                        seen = seen.saturating_add(1);
                        if seen.is_multiple_of(500) {
                            tracing::info!(
                                seen,
                                kind = update_kind(&update),
                                "[T20PROBE] bridge updates received"
                            );
                        }
                        bridge.handle(update, &client).await;
                    }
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
                // Off-loop: sender-name resolution can cost an RPC on a
                // cache miss, and the bridge loop must keep draining
                // td-core during a sync burst or the transport buffer
                // overflows (owner log 2026-12-13). Feed order is by
                // message id in State; previews are corrected by the
                // coalesced chat upserts flowing behind this.
                let bridge = Arc::clone(self);
                let client = client.clone();
                let names = Arc::clone(&self.sender_names);
                let message = map_message(&update.message);
                tokio::spawn(async move {
                    let message = named(message, &client, &names).await;
                    bridge.emit(LiveEvent::NewMessage(message));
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
                self.emit(LiveEvent::Deleted {
                    scope: crate::model::DeleteScope::Chat(update.chat_id),
                    ids: update.message_ids,
                });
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
                match cached {
                    Some(name) => {
                        self.emit(LiveEvent::Typing {
                            chat_id: update.chat_id,
                            name,
                        });
                    }
                    None => {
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
            }
            Update::UserStatus(update) => {
                self.emit(LiveEvent::Presence {
                    chat_id: update.user_id,
                    online: matches!(update.status, tdlib_rs::enums::UserStatus::Online(_)),
                });
            }
            Update::ConnectionState(update) => {
                if matches!(update.state, ConnectionState::WaitingForNetwork) {
                    self.emit(LiveEvent::Disconnected("network unavailable".into()));
                }
            }
            Update::MessageSendSucceeded(update) => {
                let random_id = self.pending.lock().await.take_ack(update.old_message_id);
                match random_id {
                    Some(random_id) => self.emit(LiveEvent::Acknowledged {
                        random_id,
                        id: update.message.id,
                        date: i64::from(update.message.date),
                    }),
                    // The sendMessage response may not have registered
                    // its local id yet (different paths race); buffer the
                    // ack briefly so registration can consume it.
                    None => {
                        self.pending.lock().await.record_early_ack(
                            update.old_message_id,
                            update.message.id,
                            i64::from(update.message.date),
                            Instant::now(),
                        );
                        tracing::debug!(
                            old_message_id = update.old_message_id,
                            "send succeeded before its id registered; buffered"
                        );
                    }
                }
            }
            Update::MessageSendFailed(update) => {
                let random_id = self.pending.lock().await.take_ack(update.old_message_id);
                match random_id {
                    Some(random_id) => self.emit(LiveEvent::SendFailed {
                        random_id,
                        error: format!(
                            "TDLib error {}: {}",
                            update.error.code, update.error.message
                        ),
                    }),
                    None => {
                        // Off-loop like NewMessage (see there).
                        let bridge = Arc::clone(self);
                        let client = client.clone();
                        let names = Arc::clone(&self.sender_names);
                        let message = map_message(&update.message);
                        tokio::spawn(async move {
                            let message = named(message, &client, &names).await;
                            bridge.emit(LiveEvent::Edited(message));
                        });
                    }
                }
            }
            Update::ChatPosition(update) => {
                self.spawn_chat_upsert(update.chat_id, client);
            }
            Update::ChatLastMessage(update) => {
                if update.last_message.is_some() {
                    self.spawn_chat_upsert(update.chat_id, client);
                }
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

    /// Fire-and-forget chat upsert: position bursts must not stall the
    /// bridge loop behind one get_chat each, and must not spawn a task
    /// per update either (a startup sync burst carries several
    /// position updates per chat). One loop per chat fetches fresh
    /// state; repeats during a fetch coalesce into one more fetch.
    fn spawn_chat_upsert(self: &Arc<Self>, chat_id: ChatId, client: &TdClient) {
        let should_start = {
            let mut coalescer = match self.upserts.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            coalescer.request(chat_id)
        };
        if !should_start {
            return;
        }
        let bridge = Arc::clone(self);
        let client = client.clone();
        tokio::spawn(async move {
            loop {
                bridge.emit_chat_upsert(chat_id, &client).await;
                let again = {
                    let mut coalescer = match bridge.upserts.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    coalescer.finish(chat_id)
                };
                if !again {
                    break;
                }
            }
        });
    }

    /// Fire-and-forget edited-message refetch, off the bridge loop.
    fn spawn_edited(self: &Arc<Self>, chat_id: ChatId, message_id: MsgId, client: &TdClient) {
        let bridge = Arc::clone(self);
        let client = client.clone();
        tokio::spawn(async move {
            bridge.emit_edited(chat_id, message_id, &client).await;
        });
    }

    /// Re-fetch one chat row after a position/last-message update, so the
    /// sidebar gets the server order, pin state and preview in one upsert.
    async fn emit_chat_upsert(&self, chat_id: ChatId, client: &TdClient) {
        match td_core::call(tdlib_rs::functions::get_chat(chat_id, client.id())).await {
            Ok(tdlib_rs::enums::Chat::Chat(chat)) => {
                // [T20PROBE] temporary; remove with the other probes.
                static EMITTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                static BATCH_MAX_DATE: std::sync::atomic::AtomicI64 =
                    std::sync::atomic::AtomicI64::new(0);
                let mapped = crate::td_real::map_chat(&chat);
                BATCH_MAX_DATE.fetch_max(mapped.date, std::sync::atomic::Ordering::Relaxed);
                let n = EMITTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if n.is_multiple_of(500) {
                    let batch_max = BATCH_MAX_DATE.swap(0, std::sync::atomic::Ordering::Relaxed);
                    tracing::info!(
                        emitted = n,
                        batch_max_date = batch_max,
                        "[T20PROBE] chat upserts emitted"
                    );
                }
                self.emit(LiveEvent::ChatUpsert(mapped));
            }
            Err(error) => {
                tracing::warn!(class = error_class(&error), "chat upsert fetch failed");
            }
        }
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
        let message = named(map_message(&message), client, &self.sender_names).await;
        self.emit(LiveEvent::Edited(message));
    }

    /// Track a requested file; deliver it now when TDLib already has it.
    pub async fn expect(self: &Arc<Self>, file: &tdlib_rs::types::File, download: Download) {
        self.pending.lock().await.insert(file.id, download);
        if file.local.is_downloading_completed && !file.local.path.is_empty() {
            let path = PathBuf::from(&file.local.path);
            self.finish(file.id, path).await;
        }
    }

    async fn file(self: &Arc<Self>, file: tdlib_rs::types::File) {
        let local = &file.local;
        if local.is_downloading_completed && !local.path.is_empty() {
            self.finish(file.id, PathBuf::from(&local.path)).await;
        } else if !local.is_downloading_active && !local.path.is_empty() {
            // The download stopped without completing; report only what the
            // worker can act on.
            let target = self.pending.lock().await.take(file.id);
            if let Some(Download::FullPhoto {
                chat_id,
                message_id,
            }) = target
            {
                self.emit(LiveEvent::FullPhotoFailed {
                    chat_id,
                    message_id,
                    error: "photo download failed".into(),
                });
            }
        }
    }

    /// Deliver a completed file to the event its request asked for.
    async fn finish(self: &Arc<Self>, file_id: i32, path: PathBuf) {
        let Some(target) = self.pending.lock().await.take(file_id) else {
            return;
        };
        match target {
            Download::Media {
                chat_id,
                message_id,
            } => {
                // Decode off-loop: the feed must render image kinds from
                // a verified raster, never from the path (tiny-skia
                // panics on undecodable image handles). Non-image files
                // simply fail the decode and keep their path for the
                // system-player tile.
                let bridge = Arc::clone(self);
                tokio::spawn(async move {
                    let image = tg_core::tg::pixels::load(path.clone(), MEDIA_PREVIEW_EDGE)
                        .await
                        .ok()
                        .map(|pixels| Arc::new(raster(pixels)));
                    bridge.emit(LiveEvent::MediaReady {
                        chat_id,
                        message_id,
                        path,
                        image,
                    });
                });
            }
            Download::FullPhoto {
                chat_id,
                message_id,
            } => match tg_core::tg::pixels::load(path, LIGHTBOX_EDGE).await {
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
                if let Ok(pixels) = tg_core::tg::pixels::load(path, edge).await {
                    self.emit(LiveEvent::AvatarReady {
                        target,
                        image: Arc::new(raster(pixels)),
                    });
                }
            }
        }
    }
}

/// [T20PROBE] static kind name for the probe counter; remove with it.
fn update_kind(update: &Update) -> &'static str {
    match update {
        Update::NewMessage(_) => "new_message",
        Update::ChatPosition(_) => "chat_position",
        Update::ChatLastMessage(_) => "chat_last_message",
        Update::ChatFolders(_) => "chat_folders",
        Update::ConnectionState(_) => "connection_state",
        Update::AuthorizationState(_) => "authorization_state",
        Update::File(_) => "file",
        _ => "other",
    }
}

/// Coarse error class for logs from detached fetch tasks: the TDLib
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

/// Fill a live message's sender name, which TDLib does not include.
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
    use super::{Download, Pending};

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
    fn upsert_requests_coalesce_per_chat_until_the_running_fetch_finishes() {
        // Startup sync burst (owner log 2026-12-13): hundreds of
        // position updates arrive at once. One fetch per chat in
        // flight; repeats during the fetch mark the chat dirty so the
        // running loop fetches one more (freshest) snapshot instead of
        // spawning a task per update.
        let mut coalescer = super::UpsertCoalescer::default();
        assert!(coalescer.request(10), "first request starts the loop");
        assert!(!coalescer.request(10), "repeat coalesces");
        assert!(!coalescer.request(10), "repeat still coalesces");
        assert!(coalescer.finish(10), "dirty: fetch again");
        assert!(!coalescer.finish(10), "clean finish stops the loop");
        assert!(
            coalescer.request(10),
            "after finishing, a new request starts again"
        );
        assert!(coalescer.request(11), "other chats are independent");
        assert!(!coalescer.finish(11), "independent chat finishes clean");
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
        pending.register_ack(4242, 77, std::time::Instant::now());
        assert_eq!(pending.take_ack(4242), Some(77));
        assert_eq!(pending.take_ack(4242), None);
        assert_eq!(pending.take_ack(1), None);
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

    #[test]
    fn an_early_ack_is_consumed_when_the_id_registers_later() {
        // updateMessageSendSucceeded arrived before the sendMessage
        // response registered the local id: the buffered ack must be
        // handed to that registration instead of being dropped.
        let mut pending = Pending::default();
        pending.record_early_ack(10, 50, 123, std::time::Instant::now());
        assert_eq!(
            pending.register_ack(10, 99, std::time::Instant::now()),
            Some((50, 123))
        );
        assert_eq!(
            pending.take_ack(10),
            None,
            "mapping was consumed, not stored"
        );

        // The normal order is untouched.
        assert_eq!(
            pending.register_ack(11, 98, std::time::Instant::now()),
            None
        );
        assert_eq!(pending.take_ack(11), Some(98));
    }

    #[test]
    fn early_acks_expire_and_the_buffer_is_bounded() {
        let mut pending = Pending::default();
        let now = std::time::Instant::now();
        pending.record_early_ack(1, 100, 1, now - std::time::Duration::from_secs(11));
        assert_eq!(pending.register_ack(1, 99, now), None, "stale ack expired");

        for id in 0..80 {
            pending.record_early_ack(1000 + id, 2000 + id, 5, now);
        }
        assert_eq!(pending.register_ack(1000, 77, now), None, "oldest evicted");
        assert!(
            pending.register_ack(1079, 78, now).is_some(),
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
