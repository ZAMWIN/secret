//! Immutable change events produced by the worker and consumed by the UI.
//!
//! Each delta carries only what changed. The UI applies them to its own
//! [`crate::state::State`] copy; no model is ever replaced wholesale unless a
//! full snapshot is explicitly requested at startup.

use std::sync::Arc;

use crate::model::{
    AvatarTarget, Chat, ChatId, DeleteScope, Folder, Message, MsgId, RasterImage, SearchHit,
    StickerRef,
};

/// Status of the sign-in flow shown before the main window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginStep {
    Phone,
    Code {
        hint: String,
    },
    Password {
        hint: String,
    },
    /// QR authentication pending; payload is the login link to render.
    /// Token-bearing: never log it.
    QrCode(String),
    LoggedIn,
    Failed(String),
}

/// Signed-in account from `getMe`, shown with initials in the drawer and Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    /// Account identity for matching the ordinary private self-chat.
    pub user_id: i64,
    pub name: String,
    pub username: String,
    pub phone: String,
    pub initials: String,
}

/// Optional peer profile panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub chat_id: ChatId,
    pub name: String,
    pub username: String,
    pub phone: String,
    pub bio: String,
    pub initials: String,
    pub color: u32,
    pub online: bool,
    /// Peer is on the main block list (private/supergroup chats).
    pub blocked: bool,
}

/// Persisted user preferences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub font_percent: u16,
    pub send_by_enter: bool,
    pub show_unread_count: bool,
    /// Download visible media previews automatically while scrolling/opening.
    pub auto_download_media: bool,
    /// Show channel view counters in bubble footers.
    pub show_views: bool,
    /// Show per-sender avatars next to group messages.
    pub show_sender_avatars: bool,
    /// Renderer backend preference (applied at startup).
    pub renderer: crate::persist::RendererPref,
    /// Selected wgpu API, applied with the renderer at startup.
    pub graphics_api: crate::persist::GraphicsApi,
    /// Size target for eligible files during automatic TDLib cleanup.
    pub storage_limit: crate::persist::StorageLimit,
    /// Interface theme (dark night vs day-blue), applied at startup.
    pub theme: crate::persist::ThemePref,
    /// Windows tray icon visibility (ADR 0012).
    pub show_tray_icon: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_percent: 100,
            send_by_enter: true,
            show_unread_count: true,
            auto_download_media: true,
            show_views: true,
            show_sender_avatars: true,
            renderer: crate::persist::RendererPref::default(),
            graphics_api: crate::persist::GraphicsApi::default(),
            storage_limit: crate::persist::StorageLimit::default(),
            theme: crate::persist::ThemePref::default(),
            show_tray_icon: true,
        }
    }
}

/// Compact connection banner state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Online,
    Offline,
    Connecting,
    Error(String),
}

/// One incremental update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    Chats(Vec<Chat>),
    /// A later dialog page; existing rows win over the server copy.
    ChatsAppend(Vec<Chat>),
    ChatUpsert(Chat),
    ChatRemoved(ChatId),
    /// A requested chat or sender avatar became available.
    AvatarReady {
        target: AvatarTarget,
        image: Arc<RasterImage>,
    },
    /// Already decoded inline images encountered in the viewport.
    PreviewsSeen {
        chat_id: ChatId,
        ids: Vec<MsgId>,
    },
    MediaLoads {
        chat_id: ChatId,
        ids: Vec<MsgId>,
        status: crate::model::MediaLoad,
    },
    /// A high-resolution photo is ready for the open lightbox, if still selected.
    FullPhotoReady {
        chat_id: ChatId,
        message_id: MsgId,
        image: Arc<RasterImage>,
    },
    /// A high-resolution photo request failed.
    FullPhotoFailed {
        chat_id: ChatId,
        message_id: MsgId,
        error: String,
    },
    Messages {
        chat_id: ChatId,
        messages: Vec<Message>,
        prepend: bool,
    },
    /// Append a newer page to an existing feed window (`LoadNewer`).
    MessagesAppend {
        chat_id: ChatId,
        messages: Vec<Message>,
    },
    /// A history page request failed; UI latches keyed on the page may retry.
    PageLoadFailed {
        chat_id: ChatId,
    },
    MessageUpsert(Message),
    MessagesRemoved {
        scope: DeleteScope,
        ids: Vec<MsgId>,
    },
    /// New reaction counters for one loaded message.
    Reactions {
        chat_id: ChatId,
        message_id: MsgId,
        reactions: Vec<crate::model::Reaction>,
    },
    /// New view count for one loaded message.
    MessageViews {
        chat_id: ChatId,
        message_id: MsgId,
        views: i64,
    },
    Selected(Option<ChatId>),
    /// Ask the feed to bring one already-loaded message into view.
    ScrollTo {
        chat_id: ChatId,
        message_id: MsgId,
    },
    /// Every message in this chat was seen, so its badge is cleared.
    ChatRead(ChatId),
    /// Cached attachments were deleted, so decoded paths are no longer valid.
    CacheCleared,
    Folders(Vec<Folder>),
    ActiveFolder(i64),
    Search {
        query: String,
        hits: Vec<SearchHit>,
        /// Query epoch assigned by the shell when the text changed; a
        /// result whose epoch is no longer current is dropped by `State`,
        /// including the A->B->A case where the strings match again.
        epoch: u64,
        /// Selection epoch captured when the search started; relevance-bound
        /// results die with the selection that requested them.
        selection_epoch: u64,
    },
    Query {
        query: String,
        epoch: u64,
    },
    Draft(String),
    Reply(Option<MsgId>),
    Editing(Option<MsgId>),
    Typing(Option<String>),
    Presence(Option<String>),
    Unread(u32),
    Login(LoginStep),
    /// A silent sign-in failure finished the current submission.
    LoginIdle,
    /// The current credential was rejected; the login step is unchanged.
    LoginError(String),
    /// The authenticated account signed out and its in-memory data is invalid.
    SignedOut,
    Profile(Option<Profile>),
    ProfilePhoto {
        chat: ChatId,
        image: Arc<RasterImage>,
    },
    /// The signed-in account (bootstrap `getMe` on the `TDLib` path).
    Me(Me),
    /// Registered proxies refreshed for the Settings proxy page.
    Proxies(Vec<crate::model::ProxyInfo>),
    ProxySettings(crate::proxy::ProxySettings),
    ProxyConnected(bool),
    ProxyChecked {
        id: i32,
        check: crate::model::ProxyCheck,
    },
    /// Pinned message for a chat refreshed (`None` = no pin).
    PinnedMessage {
        chat_id: ChatId,
        message: Option<Message>,
    },
    Settings(Settings),
    Status(Status),
    Loading(bool),
    EmojiToggle,
    EmojiClosed,
    StickerImage {
        remote_id: String,
        image: Arc<RasterImage>,
    },
    /// The sticker picker's current contents.
    Stickers(Vec<StickerRef>),
    /// Reactions available on one message, for the reaction picker.
    AvailableReactions {
        chat: ChatId,
        id: MsgId,
        emojis: Vec<String>,
    },
    MenuRights {
        request: u64,
        rights: Option<crate::model::MenuRights>,
    },
    MenuReactions {
        request: u64,
        emojis: Vec<String>,
    },
    CopyLink(String),
    Toast(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_tdesktop_like() {
        let settings = Settings::default();
        assert_eq!(settings.font_percent, 100);
        assert!(settings.send_by_enter);
    }
}
