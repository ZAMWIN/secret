//! Messages flowing through the Iced application.
//!
//! `Message::Action` is the only write path to the worker; `Message::Delta`
//! is the only read path from it. Everything else is local UI state.

use std::sync::Arc;

use iced::keyboard;
use tg_app::model::AvatarTarget;
use tg_app::{Delta, UserAction};
use tokio::sync::mpsc;

/// Target of an open context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextTarget {
    Chat(i64),
    Message { chat: i64, id: i64 },
}

/// Settings modal page (multi-page card, port 2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    Root,
    Chat,
    Notifications,
    Performance,
    Advanced,
    Proxy,
    Folders,
}

/// A form edit may contain credentials, including when pasted into the wrong field.
#[derive(Clone)]
pub struct ProxyInput(pub String);

impl std::fmt::Debug for ProxyInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Application message.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // Delta payloads dominate; iced boxes messages at runtime anyway
pub enum Message {
    /// Transport message tagged with its connection attempt.
    Connection(u64, Box<Self>),
    /// The worker subscription is live.
    Ready {
        sender: Arc<mpsc::UnboundedSender<UserAction>>,
        authorized: bool,
        queued: Arc<tokio::sync::Notify>,
    },
    /// An incremental state change from the worker.
    Delta(Delta),
    /// Forward an intent to the single writer.
    Action(UserAction),
    /// Edit the local selection before submitting a multiple-choice vote.
    PollSelection {
        chat: i64,
        id: i64,
        selected: Vec<i32>,
    },
    /// Send the forwarded message to every collected target chat.
    ConfirmForward,
    /// Open a downloaded media file in the system player/viewer.
    OpenPath(std::path::PathBuf),
    /// Composer text changed locally.
    ComposerInput(String),
    ComposerPaste(String),
    ClipboardText {
        chat: i64,
        epoch: u64,
        text: String,
    },
    ClipboardPhoto {
        chat: i64,
        epoch: u64,
        photo: Result<Option<tg_app::paste::Photo>, &'static str>,
    },
    /// Text for the pending image, independent of the chat draft.
    PhotoCaption(String),
    ConfirmPaste,
    CancelPaste,
    /// Search field changed; debounced before `CommitSearch`.
    SearchInput(String),
    /// Debounce timer fired; carries the query's epoch.
    CommitSearch {
        query: String,
        epoch: u64,
    },
    /// The single in-flight background draft write has completed.
    DraftSaved(Option<String>),
    /// The single in-flight background preferences write has completed.
    PreferencesSaved(Option<String>),
    /// Open or close the local settings panel.
    ToggleSettings,
    /// Navigate inside the settings modal (multi-page, port 2.4).
    OpenSettingsPage(SettingsPage),
    /// Back to the settings root page.
    SettingsBack,
    ProxyMenu(Option<i32>),
    ProxyAdd,
    ProxyEdit(i32),
    ProxyKeepAuth,
    ProxyCancel,
    /// Proxy form field edited: 0 host, 1 port, 2 secret, 3 username, 4 password.
    ProxyFormEdited {
        field: u8,
        value: ProxyInput,
    },
    ProxyKind(tg_app::model::ProxySpecKind),
    /// Submit the proxy form (validates, then sends `AddProxy`).
    ProxyAddSubmit,
    /// Open the Folders page in Settings from the rail.
    EditFolders,
    /// Toggle the main-menu drawer.
    ToggleDrawer,
    /// Drawer item chosen: close the drawer, then forward to the worker.
    DrawerAction(UserAction),
    /// Switch the composer emoji panel tab (Emoji / Stickers / GIFs).
    SelectEmojiTab(crate::composer::EmojiTab),
    /// Consume wheel events at the picker boundary without scrolling the feed.
    PickerScrollEnd,
    /// Open the available-reactions picker for one message.
    OpenReactionPicker {
        chat: i64,
        id: i64,
    },
    /// Close the reaction picker without choosing.
    CloseReactionPicker,
    /// Open the read-only text-selection overlay for one message.
    OpenTextSelection {
        chat: i64,
        id: i64,
        text: String,
    },
    /// Text-editor action inside the selection overlay (edits ignored).
    TextSelectionAction(iced::widget::text_editor::Action),
    /// Close the text-selection overlay.
    CloseTextSelection,
    /// Apply a font scale and persist it.
    SetFontPercent(u16),
    /// Flip whether Enter sends or only the button does.
    ToggleSendByEnter,
    /// Flip unread counters in the sidebar and title.
    ToggleUnreadCount,
    /// Flip automatic media preview downloads.
    ToggleAutoDownloadMedia,
    /// Flip channel view counters in bubble footers.
    ToggleShowViews,
    /// Flip per-sender avatars in group feeds.
    ToggleSenderAvatars,
    /// Save graphics preferences for the next launch.
    SetRenderer(tg_app::persist::RendererPref),
    SetGraphicsApi(tg_app::persist::GraphicsApi),
    /// Actual compositor information from Iced after window creation.
    GraphicsInfo {
        backend: String,
        adapter: String,
    },
    /// Cycle the `TDLib` files-cache cap preference.
    CycleStorageLimit,
    /// Measured size of the `TDLib` files directory (bytes).
    StorageSize(u64),
    /// Toggle the About/diagnostics panel.
    ToggleAbout,
    /// Measured `TDLib` db/files directory sizes for About (bytes each).
    AboutSizes {
        db: u64,
        files: u64,
    },
    /// Open a search hit: select its chat and jump to the message.
    OpenSearchHit {
        chat: i64,
        id: Option<i64>,
    },
    /// Open the system file picker for an attachment.
    PickFile,
    /// The picker closed; `Some` is the chosen path.
    FilePicked(Option<std::path::PathBuf>),
    /// Window position reported before the close is committed.
    WindowPosition(Option<iced::Point>),
    /// Flush the draft queue before letting the window close.
    CloseRequested(iced::window::Id),
    /// Shared login field changed.
    LoginInput(String),
    /// Submit the current login step.
    LoginSubmit,
    /// Start an isolated copy of the client with sample chats.
    OpenDemo,
    /// Whether the operating system started the demo process.
    DemoStarted(bool),
    /// Establish a fresh connection using the current startup configuration.
    Reconnect,
    /// Retry startup over a specific connection route.
    RetryProxyRoute(tg_app::td_real::ProxyRoute),
    /// Copy text to the system clipboard.
    Copy(String),
    /// The clipboard write finished; show a short confirmation.
    Copied,
    /// Pick a destination chat for this message.
    StartForward {
        chat: i64,
        id: i64,
    },
    /// Leave forward mode without sending.
    CancelForward,
    /// Open a validated web link in the system browser.
    OpenUrl(String),
    /// The background link launch finished; `Some` carries the error text.
    LinkOpened(Option<String>),
    /// Raw keyboard event for global shortcuts.
    KeyEvent(keyboard::Event),
    /// Open a context menu for a row or bubble.
    OpenMenu(ContextTarget),
    MenuPointer(iced::Point),
    ExpandReactions,
    /// Open an image in the full-screen photo viewer.
    OpenPhoto {
        chat: i64,
        id: i64,
    },
    /// Close the photo viewer.
    ClosePhoto,
    /// Zoom the photo viewer in one step.
    PhotoZoomIn,
    /// Zoom the photo viewer out one step.
    PhotoZoomOut,
    /// Return the photo viewer to fit-to-window.
    PhotoZoomReset,
    /// Ask for confirmation before contacting Telegram.
    ConfirmDelete {
        chat: i64,
        id: i64,
    },
    /// Dismiss any open menu or overlay.
    CloseMenu,
    /// Hide the right-docked profile panel.
    CloseProfile,
    /// Dismiss the pinned-message bar for this session (no unpin).
    DismissPinnedBar,
    /// Ask to confirm clearing a chat's history (modal box).
    ConfirmClearHistory {
        chat: i64,
    },
    /// Ask to confirm deleting a chat (modal box).
    ConfirmDeleteChat {
        chat: i64,
    },
    /// Ask to confirm deleting a custom folder (modal box).
    ConfirmDeleteFolder {
        server_id: i32,
    },
    /// Start a fresh folder form.
    FoldersNew,
    /// Edit a custom folder by app folder id (form prefill).
    FoldersEdit {
        folder_id: i64,
    },
    /// Folder form title edited.
    FolderTitleEdited(String),
    /// Cycle the folder icon choice (-1/+1).
    FolderIconCycle {
        dir: i8,
    },
    /// Toggle a folder form flag by index (see `settings_folders_page`).
    FolderBoolToggle(usize),
    /// Toggle a chat in the form's pinned list.
    FolderPinToggle(i64),
    /// Move a folder up/down in the list order.
    FolderMove {
        folder_id: i64,
        dir: i8,
    },
    /// Submit the folder form (create or edit).
    FolderSave,
    /// Reset the folder form.
    FolderFormCancel,
    /// Confirm the pending destructive modal action.
    ConfirmYes,
    /// Cancel the pending destructive modal action.
    ConfirmNo,
    /// Toggle the interface theme (dark night <-> day-blue).
    ToggleTheme,
    /// Toggle the tray icon (install/remove live).
    ToggleTrayIcon,
    /// Profile panel Message button: close dock, focus composer.
    ProfileMessage,
    ProfileSelect(i64, usize, iced::widget::text_editor::Action),
    /// Window focus changed (balloon gating).
    WindowFocus(bool),
    /// The main window was created; used only for startup timing.
    WindowOpened,
    /// Tray icon clicked: restore the window.
    TrayClicked,
    /// Toggle the in-chat search panel.
    ToggleSearch,
    /// Scroll the feed to the newest message.
    ScrollBottom,
    /// Feed viewport moved; request media in its visible window.
    FeedScrolled {
        chat: Option<i64>,
        message_ids: Vec<i64>,
        avatar_targets: Vec<AvatarTarget>,
        /// The viewport sits at the oldest loaded message.
        at_top: bool,
        /// The viewport sits at the newest loaded message.
        at_bottom: bool,
    },
    /// Sidebar viewport moved; the dialog rows have a fixed height.
    SidebarScrolled {
        offset: f32,
        height: f32,
    },
    /// Use actual window dimensions for layout after resizing.
    Resized(iced::Size),
    /// Periodic tick used to expire typing indicators.
    Tick,
    /// Smoke timer fired (`--mock --smoke`); exit once diagnostics are ready.
    SmokeElapsed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_cloneable_for_tasks() {
        let message = Message::Action(UserAction::ToggleEmoji);
        let clone = message;
        assert!(matches!(clone, Message::Action(UserAction::ToggleEmoji)));
    }
}
