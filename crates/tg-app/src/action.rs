//! Intent messages emitted by the Iced shell. The worker drains these before
//! live protocol events, so a click is never starved by an update burst.

use crate::model::{AvatarTarget, ChatId, Message, MsgId, StickerRef};
use std::path::PathBuf;

/// Everything the UI can ask the single writer to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserAction {
    /// Load folders, dialogs and the first conversation at startup.
    Bootstrap,
    SelectChat(ChatId),
    /// A clipboard image explicitly confirmed by the sender.
    SendPhoto {
        chat: ChatId,
        photo: crate::paste::Photo,
        caption: String,
    },
    SelectFolder(i64),
    SetQuery {
        query: String,
        /// Monotonic token assigned by the shell on each keystroke so a
        /// late search result can be told apart from a fresh one.
        epoch: u64,
    },
    /// Send one sticker to the captured chat (must-reach).
    SendSticker {
        chat: ChatId,
        sticker: StickerRef,
    },
    /// The shell's persisted auto-download preference, mirrored into the
    /// worker so preview downloads can be paused without a restart.
    SetAutoDownloadMedia(bool),
    /// The shell's persisted storage cap, mirrored into the worker's
    /// periodic optimizer.
    SetStorageLimit(crate::persist::StorageLimit),
    /// Mute or unmute notifications for one chat.
    SetMuted {
        chat: ChatId,
        muted: bool,
    },
    Send {
        chat: ChatId,
        text: String,
        reply_to: Option<MsgId>,
    },
    Edit {
        chat: ChatId,
        id: MsgId,
        text: String,
    },
    /// Upload a local file picked by the user and send it to `chat`.
    Attach {
        chat: ChatId,
        path: PathBuf,
    },
    Delete {
        chat: ChatId,
        id: MsgId,
        revoke: bool,
    },
    Reply {
        chat: ChatId,
        id: MsgId,
    },
    /// Submit the complete set of selected, zero-based poll options.
    Vote {
        chat: ChatId,
        id: MsgId,
        options: Vec<i32>,
    },
    /// Change a checklist item using its server task identifier.
    SetTask {
        chat: ChatId,
        id: MsgId,
        task: i32,
        done: bool,
    },
    /// Add or remove the account's reaction on one message.
    React {
        chat: ChatId,
        id: MsgId,
        emoji: String,
    },
    /// Load current permissions and quick reactions for this popup instance.
    RequestMenu {
        chat: ChatId,
        id: MsgId,
        request: u64,
    },
    CopyMessageLink {
        chat: ChatId,
        id: MsgId,
    },
    /// Fetch the reactions available on one message (picker precheck).
    RequestAvailableReactions {
        chat: ChatId,
        id: MsgId,
    },
    CancelReply,
    Forward {
        from: ChatId,
        ids: Vec<MsgId>,
        to: ChatId,
    },
    Pin {
        chat: ChatId,
        pin: bool,
    },
    /// Pin a message inside its chat (pinned-message bar).
    PinMessage {
        chat: ChatId,
        id: MsgId,
    },
    /// Remove a message pin from its chat.
    UnpinMessage {
        chat: ChatId,
        id: MsgId,
    },
    /// Block or unblock the peer of a private/supergroup chat.
    SetBlocked {
        chat: ChatId,
        blocked: bool,
    },
    /// Clear a chat's history (revoke for everyone where allowed).
    ClearHistory {
        chat: ChatId,
    },
    /// Delete a chat entirely.
    DeleteChat {
        chat: ChatId,
    },
    /// Create a custom chat folder.
    CreateFolder {
        spec: crate::model::FolderSpec,
    },
    /// Edit a custom chat folder by server id.
    EditFolder {
        server_id: i32,
        spec: crate::model::FolderSpec,
    },
    /// Delete a custom chat folder (chats stay in All).
    DeleteFolder {
        server_id: i32,
    },
    /// Reorder custom folders (server ids in new order).
    ReorderFolders {
        server_ids: Vec<i32>,
    },
    /// Reload the registered proxy list into State.
    RefreshProxies,
    UseSystemProxy,
    SetIpv6(bool),
    SetAutoSwitch(bool),
    /// Enable or disable one registered proxy.
    SetProxyEnabled {
        id: i32,
        enabled: bool,
    },
    /// Disable every registered proxy (direct connection).
    DisableProxies,
    /// Remove one registered proxy.
    RemoveProxy {
        id: i32,
    },
    /// Register a new proxy (`MTProto` secret or SOCKS5 credentials).
    AddProxy {
        spec: crate::model::ProxySpec,
    },
    EditProxy {
        id: i32,
        spec: crate::model::ProxySpec,
        keep_auth: bool,
    },
    /// Advance the server read cursor to the newest loaded message.
    MarkRead {
        chat: ChatId,
    },
    Archive {
        chat: ChatId,
        archive: bool,
    },
    LoadOlder(ChatId),
    /// Fetch messages newer than the loaded window's tail (after paging up).
    LoadNewer(ChatId),
    /// Prefetch inline images only. Never authorizes a file download.
    RequestMedia {
        chat: ChatId,
        message_ids: Vec<MsgId>,
    },
    /// Download one non-preview attachment. Opening it requires a second click.
    DownloadAttachment {
        chat: ChatId,
        message_id: MsgId,
    },
    /// Explicitly load one inline photo, including when auto-download is off.
    LoadPhotoPreview {
        chat: ChatId,
        message_id: MsgId,
    },
    /// Download a full-resolution photo for the lightbox.
    RequestFullPhoto {
        chat: ChatId,
        message_id: MsgId,
    },
    /// Download profile photos requested by visible UI rows.
    RequestAvatars(Vec<AvatarTarget>),
    JumpTo {
        chat: ChatId,
        id: MsgId,
    },
    BeginEdit {
        chat: ChatId,
        id: MsgId,
    },
    EditLast,
    CancelEdit,
    ToggleEmoji,
    CloseEmoji,
    /// First visible index in the sticker grid.
    StickerWindow(usize),
    /// Explicit download for the current grid while automatic downloads are off.
    LoadStickerPreviews,
    /// Stop fetching tiles when switching to another tab.
    LeaveStickers,
    InsertEmoji(String),
    SetTyping {
        chat: ChatId,
    },
    OpenProfile(ChatId),
    CloseProfile,
    ClearCache,
    Logout,
    LoginPhone(String),
    LoginCode(String),
    LoginPassword(String),
    /// Request a QR login link from the phone-number step.
    LoginQrCode,
    /// Wait for the pending QR login to advance (scanned/confirmed).
    LoginQrWait,
    /// Give a reconnected worker the previous worker's unresolved sends.
    RestoreUnsent(Vec<Message>),
    Retry {
        chat: ChatId,
        id: MsgId,
    },
    DismissFailed {
        chat: ChatId,
        id: MsgId,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_are_comparable_for_queue_tests() {
        assert_eq!(
            UserAction::Reply { chat: 1, id: 7 },
            UserAction::Reply { chat: 1, id: 7 }
        );
        assert_ne!(
            UserAction::Reply { chat: 1, id: 7 },
            UserAction::Reply { chat: 2, id: 7 }
        );
        assert_ne!(
            UserAction::Reply { chat: 1, id: 7 },
            UserAction::CancelReply
        );
    }
}
