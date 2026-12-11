//! TDLib update translation: live app events and file-download completion.
//!
//! [`LiveBridge`] subscribes to the client's update fan-out, keeps the small
//! shared state the [`crate::td_real::TdTg`] methods need (pending downloads and
//! chat folders) and republishes what the worker understands as
//! [`LiveEvent`]s. Downloads become `MediaReady`, `FullPhotoReady` or
//! `AvatarReady` once TDLib reports the file as locally complete.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use td_core::TdClient;
use tdlib_rs::enums::{ConnectionState, Update};
use tokio::sync::{broadcast, Mutex};

use crate::client::LiveEvent;
use crate::model::{AvatarTarget, ChatId, MsgId, RasterImage};
use crate::td_real::{map_message, map_reactions};

/// Decoded long edge for a lightbox photo.
const LIGHTBOX_EDGE: u32 = 1440;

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
#[derive(Default)]
pub struct Pending {
    files: HashMap<i32, Download>,
    /// TDLib local message id -> the worker's optimistic random id, so
    /// `updateMessageSendSucceeded/Failed` can acknowledge the right row.
    acks: HashMap<i64, i64>,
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

    /// Remember which optimistic row a local TDLib message id belongs to.
    pub fn register_ack(&mut self, local_id: i64, random_id: i64) {
        self.acks.insert(local_id, random_id);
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
}

impl Default for LiveBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveBridge {
    /// Create the bridge; nothing is subscribed until [`Self::spawn`].
    pub fn new() -> Self {
        let (live, _) = broadcast::channel(256);
        Self {
            live,
            pending: Arc::default(),
            folders: Arc::default(),
            folders_ready: Arc::default(),
            sender_names: Arc::default(),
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
        self.pending.lock().await.register_ack(local_id, random_id);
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

    /// Forward updates from `client` into live events until the stream closes.
    pub fn spawn(self: &Arc<Self>, client: &TdClient) {
        let bridge = Arc::clone(self);
        let client = client.clone();
        tokio::spawn(async move {
            let mut updates = client.subscribe();
            while let Ok(update) = updates.recv().await {
                bridge.handle(update, &client).await;
            }
        });
    }

    async fn handle(&self, update: Update, client: &TdClient) {
        match update {
            Update::NewMessage(update) => {
                let message = named(map_message(&update.message), client, &self.sender_names).await;
                self.emit(LiveEvent::NewMessage(message));
            }
            Update::MessageContent(update) => {
                self.emit_edited(update.chat_id, update.message_id, client)
                    .await;
            }
            Update::MessageEdited(update) => {
                self.emit_edited(update.chat_id, update.message_id, client)
                    .await;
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
                let name =
                    match td_core::call(tdlib_rs::functions::get_chat(update.chat_id, client.id()))
                        .await
                    {
                        Ok(tdlib_rs::enums::Chat::Chat(chat)) => chat.title,
                        _ => "Peer".into(),
                    };
                self.emit(LiveEvent::Typing {
                    chat_id: update.chat_id,
                    name,
                });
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
                    // The direct send response already produced the row;
                    // an unregistered success would only duplicate it.
                    None => {
                        tracing::debug!(
                            old_message_id = update.old_message_id,
                            "send succeeded without a registered optimistic row"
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
                        let message =
                            named(map_message(&update.message), client, &self.sender_names).await;
                        self.emit(LiveEvent::Edited(message));
                    }
                }
            }
            Update::ChatPosition(update) => self.emit_chat_upsert(update.chat_id, client).await,
            Update::ChatLastMessage(update) => {
                if update.last_message.is_some() {
                    self.emit_chat_upsert(update.chat_id, client).await;
                }
            }
            Update::File(update) => self.file(update.file).await,
            Update::ChatFolders(update) => {
                *self.folders.lock().await = update.chat_folders.clone();
                self.folders_ready.notify_one();
                // Folder definitions can arrive or change long after the
                // bootstrap fetch; republish the full list so membership
                // (including manually placed chats) is recomputed live.
                let mut folders = vec![
                    crate::model::Folder {
                        id: 0,
                        title: "All Chats".into(),
                        icon: "chats".into(),
                        ..crate::model::Folder::default()
                    },
                    crate::model::Folder {
                        id: 1,
                        title: "Archived".into(),
                        icon: "archive".into(),
                        archived: true,
                        ..crate::model::Folder::default()
                    },
                ];
                for info in &update.chat_folders {
                    if let Ok(tdlib_rs::enums::ChatFolder::ChatFolder(folder)) =
                        td_core::call(tdlib_rs::functions::get_chat_folder(info.id, client.id()))
                            .await
                    {
                        folders.push(crate::model::Folder {
                            id: crate::td_real::FOLDER_OFFSET + i64::from(info.id),
                            title: info.name.text.text.clone(),
                            icon: "folder".into(),
                            include_peers: folder.included_chat_ids,
                            exclude_peers: folder.excluded_chat_ids,
                            contacts: folder.include_contacts,
                            non_contacts: folder.include_non_contacts,
                            bots: folder.include_bots,
                            groups: folder.include_groups,
                            broadcasts: folder.include_channels,
                            exclude_muted: folder.exclude_muted,
                            exclude_read: folder.exclude_read,
                            exclude_archived: folder.exclude_archived,
                            ..crate::model::Folder::default()
                        });
                    }
                }
                self.emit(LiveEvent::Folders(folders));
            }
            _ => {}
        }
    }

    /// Re-fetch one chat row after a position/last-message update, so the
    /// sidebar gets the server order, pin state and preview in one upsert.
    async fn emit_chat_upsert(&self, chat_id: ChatId, client: &TdClient) {
        if let Ok(tdlib_rs::enums::Chat::Chat(chat)) =
            td_core::call(tdlib_rs::functions::get_chat(chat_id, client.id())).await
        {
            self.emit(LiveEvent::ChatUpsert(crate::td_real::map_chat(&chat)));
        }
    }

    /// Re-read one edited message and forward its new snapshot.
    async fn emit_edited(&self, chat_id: ChatId, message_id: MsgId, client: &TdClient) {
        let Ok(tdlib_rs::enums::Message::Message(message)) = td_core::call(
            tdlib_rs::functions::get_message(chat_id, message_id, client.id()),
        )
        .await
        else {
            return;
        };
        let message = named(map_message(&message), client, &self.sender_names).await;
        self.emit(LiveEvent::Edited(message));
    }

    /// Track a requested file; deliver it now when TDLib already has it.
    pub async fn expect(&self, file: &tdlib_rs::types::File, download: Download) {
        self.pending.lock().await.insert(file.id, download);
        if file.local.is_downloading_completed && !file.local.path.is_empty() {
            let path = PathBuf::from(&file.local.path);
            self.finish(file.id, path).await;
        }
    }

    async fn file(&self, file: tdlib_rs::types::File) {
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
    async fn finish(&self, file_id: i32, path: PathBuf) {
        let Some(target) = self.pending.lock().await.take(file_id) else {
            return;
        };
        match target {
            Download::Media {
                chat_id,
                message_id,
            } => self.emit(LiveEvent::MediaReady {
                chat_id,
                message_id,
                path,
            }),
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
    fn a_pending_ack_is_consumed_once() {
        let mut pending = Pending::default();
        pending.register_ack(4242, 77);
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
