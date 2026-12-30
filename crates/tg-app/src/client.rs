//! Async protocol boundary used by the worker and the in-process mock.
//!
//! No grammers type crosses this trait. The real adapter lives in `tg-core`
//! and converts TL objects into these plain snapshots; all app logic is
//! exercised against `MockTg`.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use crate::delta::{LoginStep, Me, Profile};
use crate::model::{
    AvatarTarget, Chat, ChatId, ChatListKind, ChatPositionPatch, DeleteScope, Folder, Message,
    MsgId, Preview, RasterImage, Reaction, SearchHit, StickerRef,
};

/// Result of accepting an optimistic send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acknowledgement {
    pub id: MsgId,
    pub date: i64,
}

/// Live event translated from the Telegram update stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveEvent {
    Disconnected(String),
    Connecting,
    Connected,
    /// The transport layer dropped updates (broadcast lag), so live
    /// state may be stale: the worker resyncs dialogs, folders and the
    /// open chat instead of trusting the partial stream.
    Resync,
    /// A later page of dialogs finished loading after the first one.
    DialogPage(Vec<Chat>),
    NewMessage(Message),
    /// The adapter publishes dialog state separately from message enrichment.
    FeedMessage(Message),
    Edited(Message),
    MediaReady {
        chat_id: ChatId,
        message_id: MsgId,
        path: PathBuf,
        /// Decoded preview raster (image kinds); `None` when decoding
        /// failed or the file is not an image. Rendering must use this,
        /// never the path, for image kinds.
        image: Option<std::sync::Arc<RasterImage>>,
    },
    MediaFailed {
        chat_id: ChatId,
        message_id: MsgId,
    },
    /// A bounded high-resolution photo finished loading for the lightbox.
    FullPhotoReady {
        chat_id: ChatId,
        message_id: MsgId,
        image: Arc<RasterImage>,
    },
    /// A requested lightbox photo failed to download or decode.
    FullPhotoFailed {
        chat_id: ChatId,
        message_id: MsgId,
        error: String,
    },
    /// A requested peer avatar finished loading.
    AvatarReady {
        target: AvatarTarget,
        image: Arc<RasterImage>,
    },
    Deleted {
        scope: DeleteScope,
        ids: Vec<MsgId>,
    },
    /// The protocol assigned a temporary id to an optimistic send.
    SendRegistered {
        chat_id: ChatId,
        local_id: MsgId,
        random_id: i64,
    },
    /// A terminal update with the complete server message and its send token.
    SendSucceeded(Message),
    /// The temporary message was deleted instead of succeeding or failing.
    SendRemoved {
        chat_id: ChatId,
        random_id: i64,
    },
    Acknowledged {
        random_id: i64,
        id: MsgId,
        date: i64,
    },
    /// An optimistic send failed asynchronously after local acceptance.
    SendFailed {
        random_id: i64,
        code: i32,
        error: String,
    },
    /// A chat row changed outside a new message (position, pin, last message).
    ChatUpsert(Chat),
    /// Server position for one chat in one list, applied to State as
    /// sent — dialog order is the server's, never inferred locally.
    ChatPosition(ChatPositionPatch),
    /// Last-message change carrying its preview fields and the chat's
    /// new positions in the same event.
    ChatLastMessage {
        chat_id: ChatId,
        preview: Preview,
        date: i64,
        preview_outgoing: bool,
        positions: Vec<ChatPositionPatch>,
    },
    /// Incoming messages were read elsewhere: authoritative unread count.
    ChatReadInbox {
        chat_id: ChatId,
        unread_count: u32,
    },
    /// A brand-new chat arrived whole in the update payload.
    NewChat(Chat),
    /// A chat entered or left one list (main/archive/folder).
    ChatListMembership {
        chat_id: ChatId,
        list: ChatListKind,
        added: bool,
    },
    /// The full folder list changed (custom folders arrived or changed).
    Folders(Vec<Folder>),
    Typing {
        chat_id: ChatId,
        name: String,
    },
    Read {
        chat_id: ChatId,
        id: MsgId,
    },
    /// Reactions changed on one message.
    Reactions {
        chat_id: ChatId,
        message_id: MsgId,
        reactions: Vec<Reaction>,
    },
    /// View count changed on one loaded message (channel post).
    MessageViews {
        chat_id: ChatId,
        message_id: MsgId,
        views: i64,
    },
    Presence {
        chat_id: ChatId,
        online: bool,
    },
}

/// Everything the worker needs from Telegram.
pub trait TgClient: Send + Sync + 'static {
    fn chats(&self) -> impl Future<Output = anyhow::Result<Vec<Chat>>> + Send;
    fn folders(&self) -> impl Future<Output = anyhow::Result<Vec<Folder>>> + Send;
    /// Signed-in account for the drawer cover / Settings root.
    /// The grammers adapter uses the default `None`.
    fn me(&self) -> impl Future<Output = anyhow::Result<Option<Me>>> + Send {
        std::future::ready(Ok(None))
    }
    /// The chat's pinned message, if any (default: none — frozen path).
    fn pinned_message(
        &self,
        chat_id: ChatId,
    ) -> impl Future<Output = anyhow::Result<Option<Message>>> + Send {
        let _ = chat_id;
        std::future::ready(Ok(None))
    }
    /// Pin a message inside its chat (default: unsupported).
    fn pin_message(
        &self,
        chat_id: ChatId,
        id: MsgId,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = (chat_id, id);
        std::future::ready(Err(anyhow::anyhow!(
            "pinning is not supported on this backend"
        )))
    }
    /// Remove a message pin (default: unsupported).
    fn unpin_message(
        &self,
        chat_id: ChatId,
        id: MsgId,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = (chat_id, id);
        std::future::ready(Err(anyhow::anyhow!(
            "unpinning is not supported on this backend"
        )))
    }
    /// Startup routing policy applied by the adapter.
    fn proxy_settings(&self) -> crate::proxy::ProxySettings {
        Default::default()
    }
    /// Latest confirmed transport readiness, including events before subscription.
    fn connected(&self) -> bool {
        false
    }
    /// Apply TDLib's IPv6 preference.
    fn prefer_ipv6(&self, _enabled: bool) -> impl Future<Output = anyhow::Result<()>> + Send {
        std::future::ready(Err(anyhow::anyhow!("IPv6 preference unavailable")))
    }
    /// Resolve and select the Windows proxy.
    fn use_system_proxy(&self) -> impl Future<Output = anyhow::Result<()>> + Send {
        std::future::ready(Err(anyhow::anyhow!("system proxy unavailable")))
    }
    /// Registered proxies for the Settings proxy page (default: none).
    fn proxies(&self) -> impl Future<Output = anyhow::Result<Vec<crate::model::ProxyInfo>>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
    /// Probe one registered endpoint without changing the selected route.
    fn ping_proxy(
        &self,
        _id: i32,
    ) -> impl Future<Output = anyhow::Result<std::time::Duration>> + Send {
        std::future::ready(Err(anyhow::anyhow!("proxy checks unavailable")))
    }
    /// Register and enable a proxy, returning its database id.
    fn add_proxy(
        &self,
        spec: crate::model::ProxySpec,
    ) -> impl Future<Output = anyhow::Result<i32>> + Send {
        let _ = spec;
        std::future::ready(Err(anyhow::anyhow!(
            "proxy management is not supported on this backend"
        )))
    }
    /// Replace one registered endpoint, retaining its selection state.
    fn edit_proxy(
        &self,
        _id: i32,
        _spec: crate::model::ProxySpec,
        _keep_auth: bool,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        std::future::ready(Err(anyhow::anyhow!("proxy editing unavailable")))
    }
    /// Enable/disable one registered proxy (default: unsupported).
    fn set_proxy_enabled(
        &self,
        id: i32,
        enabled: bool,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = (id, enabled);
        std::future::ready(Err(anyhow::anyhow!(
            "proxy management is not supported on this backend"
        )))
    }
    /// Disable every registered proxy (default: unsupported).
    fn disable_proxies(&self) -> impl Future<Output = anyhow::Result<()>> + Send {
        std::future::ready(Err(anyhow::anyhow!(
            "proxy management is not supported on this backend"
        )))
    }
    /// Remove one registered proxy (default: unsupported).
    fn remove_proxy(&self, id: i32) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = id;
        std::future::ready(Err(anyhow::anyhow!(
            "proxy management is not supported on this backend"
        )))
    }
    /// Block/unblock the peer (default: unsupported).
    fn set_blocked(
        &self,
        chat_id: ChatId,
        blocked: bool,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = (chat_id, blocked);
        std::future::ready(Err(anyhow::anyhow!(
            "blocking is not supported on this backend"
        )))
    }
    /// Clear a chat's history (default: unsupported).
    fn clear_history(&self, chat_id: ChatId) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = chat_id;
        std::future::ready(Err(anyhow::anyhow!(
            "clearing history is not supported on this backend"
        )))
    }
    /// Delete a chat entirely (default: unsupported).
    fn delete_chat(&self, chat_id: ChatId) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = chat_id;
        std::future::ready(Err(anyhow::anyhow!(
            "deleting chats is not supported on this backend"
        )))
    }
    /// Create a custom folder (default: unsupported).
    fn create_folder(
        &self,
        spec: crate::model::FolderSpec,
    ) -> impl Future<Output = anyhow::Result<Folder>> + Send {
        let _ = spec;
        std::future::ready(Err(anyhow::anyhow!(
            "folder management is not supported on this backend"
        )))
    }
    /// Edit a custom folder (default: unsupported).
    fn edit_folder(
        &self,
        server_id: i32,
        spec: crate::model::FolderSpec,
    ) -> impl Future<Output = anyhow::Result<Folder>> + Send {
        let _ = (server_id, spec);
        std::future::ready(Err(anyhow::anyhow!(
            "folder management is not supported on this backend"
        )))
    }
    /// Delete a custom folder (default: unsupported).
    fn delete_folder(&self, server_id: i32) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = server_id;
        std::future::ready(Err(anyhow::anyhow!(
            "folder management is not supported on this backend"
        )))
    }
    /// Reorder custom folders (default: unsupported).
    fn reorder_folders(
        &self,
        server_ids: Vec<i32>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        let _ = server_ids;
        std::future::ready(Err(anyhow::anyhow!(
            "folder management is not supported on this backend"
        )))
    }
    fn history(
        &self,
        chat_id: ChatId,
        offset_id: MsgId,
        limit: usize,
    ) -> impl Future<Output = anyhow::Result<Vec<Message>>> + Send;
    fn request_media(
        &self,
        chat_id: ChatId,
        message_ids: Vec<MsgId>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Fetch an attachment explicitly chosen in the feed.
    fn request_attachment(
        &self,
        chat_id: ChatId,
        message_id: MsgId,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        self.request_media(chat_id, vec![message_id])
    }
    fn request_full_photo(
        &self,
        chat_id: ChatId,
        message_id: MsgId,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn request_avatars(
        &self,
        targets: Vec<AvatarTarget>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn send(
        &self,
        message: Message,
    ) -> impl Future<Output = anyhow::Result<Acknowledgement>> + Send;
    /// Sendable stickers for the composer picker (may be empty).
    fn stickers(&self) -> impl Future<Output = anyhow::Result<Vec<StickerRef>>> + Send;
    /// Load a still thumbnail for the picker, respecting the media preference.
    fn sticker_thumbnail(
        &self,
        _original: &str,
        _auto_download: bool,
    ) -> impl Future<Output = Option<Arc<RasterImage>>> + Send {
        std::future::ready(None)
    }
    /// Send one sticker as the optimistic `message` row.
    fn send_sticker(
        &self,
        message: Message,
        sticker: StickerRef,
    ) -> impl Future<Output = anyhow::Result<Acknowledgement>> + Send;
    fn edit(
        &self,
        chat_id: ChatId,
        id: MsgId,
        text: String,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Send a confirmed clipboard photo without a filename caption.
    fn send_photo(
        &self,
        _chat: ChatId,
        _path: PathBuf,
        _size: (i32, i32),
        _caption: String,
        _token: i64,
    ) -> impl Future<Output = anyhow::Result<Message>> + Send {
        async { anyhow::bail!("photo uploads unavailable on this backend") }
    }
    /// Upload `path` and send it to `chat_id`, returning the sent message.
    fn send_file(
        &self,
        chat_id: ChatId,
        path: PathBuf,
        random_id: i64,
    ) -> impl Future<Output = anyhow::Result<Message>> + Send;
    fn delete(
        &self,
        chat_id: ChatId,
        ids: Vec<MsgId>,
        revoke: bool,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Forward `ids` from `from` to `to`, keeping media and author attribution.
    fn forward(
        &self,
        from: ChatId,
        ids: Vec<MsgId>,
        to: ChatId,
    ) -> impl Future<Output = anyhow::Result<Vec<Message>>> + Send;
    fn read(&self, chat_id: ChatId, id: MsgId) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Set the vote for a regular poll or quiz.
    fn vote(
        &self,
        _chat: ChatId,
        _id: MsgId,
        _options: Vec<i32>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        async { anyhow::bail!("polls unavailable on this backend") }
    }
    /// Mark one task complete or reopen it.
    fn set_task(
        &self,
        _chat: ChatId,
        _id: MsgId,
        _task: i32,
        _done: bool,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        async { anyhow::bail!("checklists unavailable on this backend") }
    }
    /// Set the account's emoji reaction on one message.
    fn react(
        &self,
        chat_id: ChatId,
        id: MsgId,
        emoji: String,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Backends without per-message permissions retain their existing actions.
    fn menu_rights(
        &self,
        _chat: ChatId,
        _id: MsgId,
    ) -> impl Future<Output = anyhow::Result<crate::model::MenuRights>> + Send {
        async {
            Ok(crate::model::MenuRights {
                reply: true,
                edit: true,
                pin: true,
                copy: true,
                forward: true,
                revoke: true,
                ..Default::default()
            })
        }
    }
    fn message_link(
        &self,
        _chat: ChatId,
        _id: MsgId,
    ) -> impl Future<Output = anyhow::Result<String>> + Send {
        async { anyhow::bail!("message links unavailable") }
    }
    /// List available emoji reactions in display order, excluding premium-only reactions.
    fn available_reactions(
        &self,
        chat_id: ChatId,
        id: MsgId,
    ) -> impl Future<Output = anyhow::Result<Vec<String>>> + Send;
    fn pin(&self, chat_id: ChatId, pin: bool) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn archive(
        &self,
        chat_id: ChatId,
        archive: bool,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn mute(&self, chat_id: ChatId, muted: bool)
        -> impl Future<Output = anyhow::Result<()>> + Send;
    fn search(&self, query: String) -> impl Future<Output = anyhow::Result<Vec<SearchHit>>> + Send;
    /// Search inside one chat's history.
    fn search_in_chat(
        &self,
        chat: ChatId,
        query: String,
    ) -> impl Future<Output = anyhow::Result<Vec<SearchHit>>> + Send;
    fn profile(&self, chat_id: ChatId) -> impl Future<Output = anyhow::Result<Profile>> + Send;

    /// Higher resolution portrait for the open profile only.
    fn profile_photo(
        &self,
        _chat: ChatId,
    ) -> impl Future<Output = Option<Arc<RasterImage>>> + Send {
        std::future::ready(None)
    }
    /// Delete cached attachments and avatars, returning the number of files.
    fn clear_cache(&self) -> impl Future<Output = anyhow::Result<usize>> + Send;
    /// Approximate file bytes, when supported by the backend. Excludes the database.
    fn estimated_file_bytes(&self) -> impl Future<Output = anyhow::Result<Option<i64>>> + Send {
        std::future::ready(Ok(None))
    }
    /// Request cleanup of eligible files using `limit`, returning freed bytes.
    fn optimize_storage(
        &self,
        limit: crate::persist::StorageLimit,
    ) -> impl Future<Output = anyhow::Result<i64>> + Send;
    fn typing(&self, chat_id: ChatId) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn login_phone(&self, phone: String) -> impl Future<Output = anyhow::Result<LoginStep>> + Send;
    fn login_code(&self, code: String) -> impl Future<Output = anyhow::Result<LoginStep>> + Send;
    fn login_password(
        &self,
        password: String,
    ) -> impl Future<Output = anyhow::Result<LoginStep>> + Send;
    /// Request QR authentication; returns the step carrying the login link.
    fn login_qr(&self) -> impl Future<Output = anyhow::Result<LoginStep>> + Send;
    /// Wait for a pending QR login to advance (confirm/2FA/fresh link).
    fn login_qr_wait(&self) -> impl Future<Output = anyhow::Result<LoginStep>> + Send;
    fn sign_out(&self) -> impl Future<Output = anyhow::Result<()>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledgement_identity_is_stable() {
        let a = Acknowledgement { id: 1, date: 2 };
        assert_eq!(a, Acknowledgement { id: 1, date: 2 });
    }
}
