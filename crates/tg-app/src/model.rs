//! Immutable snapshots of conversations, messages and folders.
//!
//! The worker is the only writer of these types; the UI receives owned
//! clones through deltas. Every type derives `PartialEq` so deltas can be
//! reduced to actual changes before they cross the channel.

use std::path::PathBuf;
use std::sync::Arc;

/// Stable conversation identifier (peer id for private chats, `-chat_id` for
/// basic groups, `-100<channel_id>` for channels).
pub type ChatId = i64;
/// Telegram message identifier, or a negative local id before acknowledgement.
pub type MsgId = i64;

/// Target of an on-demand profile-photo request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AvatarTarget {
    /// Profile photo for a conversation row.
    Chat(ChatId),
    /// Profile photo for a message author.
    Sender(i64),
}

/// Build one- or two-character initials for avatar fallbacks.
pub fn initials(name: &str) -> String {
    let words: Vec<_> = name.split_whitespace().collect();
    let Some(first) = words.first() else {
        return String::new();
    };
    let first = first.chars().next().map(char::to_uppercase);
    let Some(first) = first else {
        return String::new();
    };
    let mut result: String = first.collect();
    if let Some(last) = words.last().filter(|_| words.len() > 1) {
        if let Some(character) = last.chars().next() {
            result.extend(character.to_uppercase());
        }
    }
    result
}

/// Telegram IDs outside channels are account-wide; channel IDs are peer-local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteScope {
    Chat(ChatId),
    NonChannel,
}

impl DeleteScope {
    /// Whether a chat belongs to this update's message-ID space.
    #[must_use]
    pub const fn matches(self, chat: ChatId) -> bool {
        match self {
            Self::Chat(id) => chat == id,
            // Bot API dialog IDs below this boundary are channel-like peers.
            Self::NonChannel => chat > -1_000_000_000_000,
        }
    }
}

/// Conversation kind, used for avatar shape and title formatting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    Private,
    Group,
    Channel,
    Saved,
}

/// Attachment kind shown as a coloured caption in the sidebar and feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Sticker,
    Gif,
    Video,
    VideoNote,
    Voice,
    Audio,
    File,
}

impl MediaKind {
    /// Only still images have an automatic feed preview. Other kinds need a click.
    #[must_use]
    pub const fn has_inline_preview(self) -> bool {
        matches!(self, Self::Photo | Self::Sticker)
    }

    /// English label used in previews and bubbles.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Photo => "Photo",
            Self::Sticker => "Sticker",
            Self::Gif => "GIF",
            Self::Video => "Video",
            Self::VideoNote => "Video message",
            Self::Voice => "Voice message",
            Self::Audio => "Audio",
            Self::File => "File",
        }
    }

    /// Whether the feed renders this kind through the image widget.
    /// Everything else gets a labeled tile (opening the downloaded file
    /// in the system player on click), because the image widget cannot
    /// decode video, audio or arbitrary documents.
    #[must_use]
    pub const fn is_image(self) -> bool {
        matches!(self, Self::Photo | Self::Sticker | Self::Gif)
    }

    /// Guess the kind from a file extension; unknown files stay generic.
    pub fn from_path(path: &std::path::Path) -> Self {
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("jpg" | "jpeg" | "png" | "webp") => Self::Photo,
            Some("gif") => Self::Gif,
            Some("mp4" | "mov" | "webm") => Self::Video,
            Some("mp3" | "wav" | "flac" | "m4a") => Self::Audio,
            Some("ogg" | "opus") => Self::Voice,
            _ => Self::File,
        }
    }
}

/// Playback duration as `M:SS` (or `H:MM:SS` past an hour); 0 when unknown.
#[must_use]
pub fn format_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let whole_minutes = seconds / 60;
    if whole_minutes >= 60 {
        format!(
            "{}:{:02}:{:02}",
            whole_minutes / 60,
            whole_minutes % 60,
            seconds % 60
        )
    } else {
        format!("{whole_minutes}:{:02}", seconds % 60)
    }
}

/// Outgoing delivery state. `Read` follows `Sent` after the peer's read event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendState {
    Sending,
    Sent,
    Read,
    Failed,
}

/// Sidebar preview; groups colour the sender name, media gets a label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    Empty,
    Text(String),
    Sender {
        name: String,
        color: u32,
        text: String,
    },
    Media {
        kind: MediaKind,
        caption: String,
    },
    Draft(String),
}

impl Preview {
    /// One-line visible label (the sender prefix is kept for groups).
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Text(text) | Self::Draft(text) => text.clone(),
            Self::Sender { name, text, .. } => format!("{name}: {text}"),
            Self::Media { kind, caption } => {
                if caption.is_empty() {
                    kind.label().to_owned()
                } else {
                    format!("{}: {}", kind.label(), caption)
                }
            }
        }
    }
}

/// Decoded RGBA image data shared by snapshots without copying pixel buffers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

/// A conversation row in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: ChatId,
    pub title: String,
    pub kind: ChatKind,
    /// Peer identity for an ordinary private chat. Secret chats leave this empty.
    pub private_user_id: Option<i64>,
    pub is_contact: bool,
    pub is_bot: bool,
    pub initials: String,
    pub color: u32,
    pub avatar: Option<Arc<RasterImage>>,
    /// Whether the server says this chat has a profile photo. Distinguishes
    /// "photo removed" (clear the shown avatar) from "not decoded yet".
    pub has_photo: bool,
    pub preview: Preview,
    /// Last message is ours (sidebar preview tick, tdesktop dialogs).
    pub preview_outgoing: bool,
    /// Last outgoing message read by the peer (double tick).
    pub preview_read: bool,
    /// Verified account/channel badge after the name.
    pub verified: bool,
    pub date: i64,
    pub unread: u32,
    pub pinned: bool,
    /// Server position order (`TDLib` `ChatPosition.order`, descending);
    /// 0 = unknown (mock/grammers), where the legacy pinned+date sort applies.
    pub order: i64,
    pub muted: bool,
    pub archived: bool,
    pub unread_mark: bool,
    pub online: bool,
    pub draft: String,
    pub folders: Vec<i64>,
    /// Folder membership supplied by the server (`TDLib` list positions);
    /// retained across rule refreshes, unlike rule-derived `folders`.
    pub server_folders: Vec<i64>,
}

/// One sidebar chat list a position can belong to. `Folder` carries the
/// model folder id (already offset past the reserved All/Archived ids),
/// matching `Chat::server_folders` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatListKind {
    Main,
    Archive,
    Folder(i64),
}

impl ChatListKind {
    /// The `server_folders` id for this list (0 = All, 1 = Archived).
    #[must_use]
    pub const fn folder_id(self) -> i64 {
        match self {
            Self::Main => 0,
            Self::Archive => 1,
            Self::Folder(id) => id,
        }
    }
}

/// One server `ChatPosition` applied to a dialog row: the order sort
/// key for its list and whether that list pins the chat. Order 0 means
/// "removed from this list" (`TDLib` semantics), not "unknown".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatPositionPatch {
    pub chat_id: ChatId,
    pub list: ChatListKind,
    pub order: i64,
    pub pinned: bool,
}

/// One registered proxy server for the Settings proxy page.
/// Credentials are deliberately not carried here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyInfo {
    pub id: i32,
    /// Display kind: "`MTProto`", "SOCKS5" or "HTTP".
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub enabled: bool,
    pub check: ProxyCheck,
}

/// Reachability of this endpoint, independent of route selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyCheck {
    Checking,
    Available(std::time::Duration),
    Unavailable,
}

/// Proxy creation request from the Settings proxy page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxySpecKind {
    Mtproto,
    Socks5,
    Http,
}

impl ProxySpecKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mtproto => "MTProto",
            Self::Socks5 => "SOCKS5",
            Self::Http => "HTTP",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ProxySpec {
    pub kind: ProxySpecKind,
    pub host: String,
    pub port: u16,
    /// `MTProto` hex secret (Mtproto kind only).
    pub secret: String,
    /// Optional SOCKS5 or HTTP credentials.
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for ProxySpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxySpec")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Request to create or edit a chat folder in Settings.
/// `icon_name` is the `TDLib` server icon name ("Group", "Bots", …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSpec {
    pub title: String,
    pub icon_name: String,
    pub color_id: i32,
    pub pinned_chat_ids: Vec<i64>,
    pub included_chat_ids: Vec<i64>,
    pub excluded_chat_ids: Vec<i64>,
    pub exclude_muted: bool,
    pub exclude_read: bool,
    pub exclude_archived: bool,
    pub include_contacts: bool,
    pub include_non_contacts: bool,
    pub include_bots: bool,
    pub include_groups: bool,
    pub include_channels: bool,
}

/// Reply reference shown above a bubble.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Zero for a quote from another chat with no local jump target.
    pub id: MsgId,
    pub sender: String,
    pub snippet: String,
}

/// One emoji reaction under a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    pub emoji: String,
    pub count: i32,
    pub chosen: bool,
}

impl From<tg_core::tg::client::ReactionInfo> for Reaction {
    fn from(info: tg_core::tg::client::ReactionInfo) -> Self {
        Self {
            emoji: info.emoji,
            count: info.count,
            chosen: info.chosen,
        }
    }
}

/// Toggle the account's reaction with `emoji`, keeping counters consistent.
pub fn toggle_reaction(reactions: &mut Vec<Reaction>, emoji: &str) {
    if let Some(row) = reactions.iter_mut().find(|row| row.emoji == emoji) {
        if row.chosen {
            row.chosen = false;
            row.count = row.count.saturating_sub(1);
        } else {
            row.chosen = true;
            row.count = row.count.saturating_add(1);
        }
    } else {
        reactions.push(Reaction {
            emoji: emoji.to_owned(),
            count: 1,
            chosen: true,
        });
    }
    reactions.retain(|row| row.count > 0);
}

/// Actions available for one message at the time the menu opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MenuRights {
    pub reply: bool,
    pub edit: bool,
    pub pin: bool,
    pub copy: bool,
    pub link: bool,
    pub forward: bool,
    pub delete_self: bool,
    pub revoke: bool,
}

/// Outstanding inline photo or explicit attachment request in the selected chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaLoad {
    Loading(std::time::Instant),
    Failed,
}

/// Whether a sticker has a still file the worker can request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickerPreview {
    Available,
    Missing,
    /// The cached file failed decoding. Clearing the cache allows a retry.
    Invalid,
}

/// Structured content shared by feed snapshots. `Message::text` stays compact
/// for notifications, search, reply excerpts and dialog previews.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageDetail {
    Service,
    Pin {
        target: MsgId,
    },
    Sticker {
        emoji: String,
        preview: StickerPreview,
    },
    Link {
        site: String,
        title: String,
        description: String,
        url: String,
        above: bool,
    },
    Poll(Poll),
    Checklist {
        tasks: Vec<ChecklistItem>,
        editable: bool,
    },
    Info {
        body: String,
    },
}

/// Server-provided checklist item. Identifiers need not be contiguous.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecklistItem {
    pub id: i32,
    pub text: String,
    pub done: bool,
}

/// Poll option in wire order. Results are hidden until available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollOption {
    pub text: String,
    pub chosen: bool,
    pub percent: Option<i32>,
    pub voters: Option<i32>,
}

/// A regular poll or single-attempt quiz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Poll {
    pub options: Vec<PollOption>,
    pub voters: i32,
    pub anonymous: bool,
    pub multiple: bool,
    pub closed: bool,
    pub pending: bool,
    pub quiz: bool,
    pub correct: Option<usize>,
    pub explanation: String,
}

impl Poll {
    /// Validate a sorted selection against the latest message snapshot.
    pub fn can_submit(&self, selected: &[i32]) -> bool {
        !self.closed
            && !self.pending
            && !selected.is_empty()
            && (self.multiple || selected.len() == 1)
            && !(self.quiz && self.options.iter().any(|o| o.chosen))
            && selected.windows(2).all(|pair| pair[0] < pair[1])
            && selected
                .iter()
                .all(|&i| usize::try_from(i).is_ok_and(|i| i < self.options.len()))
    }
}

/// One feed message. Text spans are resolved by `crate::text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: MsgId,
    pub chat_id: ChatId,
    pub sender_id: i64,
    pub sender_name: String,
    pub sender_color: u32,
    pub text: String,
    /// Entity-annotated markup (`**bold**`, `` `code` ``, links) when the
    /// protocol supplied entities; `None` means `text` is already plain.
    pub rich_text: Option<String>,
    pub detail: Option<Arc<MessageDetail>>,
    pub date: i64,
    pub outgoing: bool,
    pub state: SendState,
    pub reply: Option<Reply>,
    pub media: Option<MediaKind>,
    /// Decoded preview raster for image kinds. Rendering goes through
    /// this (never a file path): tiny-skia panics on undecodable image
    /// handles, so paths are only trusted after a successful decode.
    pub media_image: Option<Arc<RasterImage>>,
    /// Playback length in seconds for voice/video/audio; 0 when unknown.
    pub media_duration: i64,
    pub media_dimensions: Option<(u32, u32)>,
    pub media_path: Option<PathBuf>,
    pub edited: bool,
    pub reactions: Vec<Reaction>,
    /// Channel-post view count; 0 means unknown/not shown.
    pub views: i64,
    /// Author signature for channel posts / anonymous admins; empty when none.
    pub author_signature: String,
    pub random_id: i64,
}

impl Message {
    /// Only ordinary outgoing text can use the text-edit RPC.
    pub fn can_edit_text(&self) -> bool {
        self.id > 0
            && self.outgoing
            && self.media.is_none()
            && matches!(
                self.detail.as_deref(),
                None | Some(MessageDetail::Link { .. })
            )
    }

    /// Service events occupy a separate row between conversation groups.
    pub fn is_service(&self) -> bool {
        matches!(
            self.detail.as_deref(),
            Some(MessageDetail::Service | MessageDetail::Pin { .. })
        )
    }

    /// Fallback glyph for stickers, kept out of the message caption.
    pub fn sticker_emoji(&self) -> Option<&str> {
        match self.detail.as_deref() {
            Some(MessageDetail::Sticker { emoji, .. }) if !emoji.trim().is_empty() => Some(emoji),
            _ => None,
        }
    }

    /// Only the TDLib and mock sticker rows carry preview metadata.
    pub(crate) fn sticker_preview_mut(&mut self) -> Option<&mut StickerPreview> {
        if self.media != Some(MediaKind::Sticker) {
            return None;
        }
        match Arc::make_mut(self.detail.as_mut()?) {
            MessageDetail::Sticker { preview, .. } => Some(preview),
            _ => None,
        }
    }

    /// Whether the feed may request this row without a user gesture.
    #[must_use]
    pub fn needs_preview(&self) -> bool {
        self.id > 0 && self.media.is_some_and(MediaKind::has_inline_preview) && self.media_pending()
    }

    /// Whether this row still needs a file or a decoded image.
    pub fn media_pending(&self) -> bool {
        if self.media == Some(MediaKind::Photo) {
            return self.media_image.is_none();
        }
        if self.media == Some(MediaKind::Sticker) {
            return self.media_image.is_none()
                && !matches!(
                    self.detail.as_deref(),
                    Some(MessageDetail::Sticker {
                        preview: StickerPreview::Missing | StickerPreview::Invalid,
                        ..
                    })
                );
        }
        self.media.is_some()
            && (self.media_path.is_none()
                || (self.media.is_some_and(MediaKind::is_image) && self.media_image.is_none()))
    }
}

impl Reply {
    /// Build a compact quote for replying to a message.
    pub(crate) fn from_message(message: &Message) -> Self {
        let mut reply = Self::from_text(message.id, message.sender_name.clone(), &message.text);
        if reply.snippet.is_empty() {
            message
                .media
                .map_or("Message", MediaKind::label)
                .clone_into(&mut reply.snippet);
        }
        reply
    }

    /// Build a quote from a sender name and text fetched from the server.
    pub(crate) fn from_text(id: MsgId, sender: String, text: &str) -> Self {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut snippet: String = text.chars().take(80).collect();
        if text.chars().count() > 80 {
            snippet.push('…');
        }
        Self {
            id,
            sender,
            snippet,
        }
    }
}

/// A folder in the navigation rail. Id `0` is All, `1` is Archived.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    pub id: i64,
    pub title: String,
    pub icon: String,
    /// Loaded chats with unread messages or a manual unread mark.
    pub unread: u32,
    pub archived: bool,
    pub include_peers: Vec<ChatId>,
    pub exclude_peers: Vec<ChatId>,
    pub contacts: bool,
    pub non_contacts: bool,
    pub bots: bool,
    pub groups: bool,
    pub broadcasts: bool,
    pub exclude_muted: bool,
    pub exclude_read: bool,
    pub exclude_archived: bool,
}

/// One sendable sticker from the picker's fixture/server list. The
/// picker and sending use the original remote file id, which
/// `TDLib` resolves without the client holding the sticker bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StickerRef {
    pub emoji: String,
    /// The picker knows whether the optimistic row can fetch a still image.
    pub has_preview: bool,
    pub remote_id: String,
    pub width: u32,
    pub height: u32,
}

/// One chat or message search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub chat_id: ChatId,
    pub message_id: Option<MsgId>,
    pub title: String,
    pub snippet: String,
}

/// Telegram Desktop's seven peer colours.
pub const SENDER_COLORS: [u32; 7] = [
    0xe1_70_76, 0xfa_a7_74, 0xfd_d7_61, 0x7b_c8_62, 0x65_aa_dd, 0xaf_7f_e1, 0xee_7f_de,
];

/// Stable colour for a sender id, so a person keeps one accent across chats.
#[must_use]
pub const fn sender_color(sender_id: i64) -> u32 {
    let index = (sender_id.unsigned_abs() % SENDER_COLORS.len() as u64) as usize;
    SENDER_COLORS[index]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling_keeps_one_entry_per_emoji() {
        let mut reactions = Vec::new();
        toggle_reaction(&mut reactions, "👍");
        assert_eq!(
            reactions,
            vec![Reaction {
                emoji: "👍".into(),
                count: 1,
                chosen: true
            }]
        );
        toggle_reaction(&mut reactions, "👍");
        assert_eq!(reactions.len(), 0);

        toggle_reaction(&mut reactions, "❤️");
        toggle_reaction(&mut reactions, "👍");
        assert_eq!(reactions.len(), 2);
    }

    #[test]
    fn toggling_an_unlisted_emoji_string_creates_and_removes_a_chip() {
        let mut reactions = Vec::new();
        toggle_reaction(&mut reactions, "🛸");
        assert_eq!(
            reactions,
            vec![Reaction {
                emoji: "🛸".into(),
                count: 1,
                chosen: true
            }]
        );
        toggle_reaction(&mut reactions, "🛸");
        assert_eq!(reactions.len(), 0);
    }

    #[test]
    fn sender_colors_are_stable_and_spread_across_the_palette() {
        assert_eq!(sender_color(42), sender_color(42));
        assert_ne!(sender_color(42), sender_color(43));
        assert!(SENDER_COLORS.contains(&sender_color(42)));
        assert!(SENDER_COLORS.contains(&sender_color(-1_000_000_000_001)));
    }

    #[test]
    fn media_labels_and_preview() {
        assert_eq!(MediaKind::Sticker.label(), "Sticker");
        let preview = Preview::Sender {
            name: "Ada".into(),
            color: 0x52_88_c1,
            text: "hello".into(),
        };
        assert_eq!(preview.label(), "Ada: hello");
        let media = Preview::Media {
            kind: MediaKind::Photo,
            caption: String::new(),
        };
        assert_eq!(media.label(), "Photo");
    }

    #[test]
    fn attachment_kind_follows_the_extension() {
        use std::path::Path;

        assert_eq!(MediaKind::from_path(Path::new("a.JPG")), MediaKind::Photo);
        assert_eq!(MediaKind::from_path(Path::new("a.png")), MediaKind::Photo);
        assert_eq!(MediaKind::from_path(Path::new("a.gif")), MediaKind::Gif);
        assert_eq!(MediaKind::from_path(Path::new("a.mp4")), MediaKind::Video);
        assert_eq!(MediaKind::from_path(Path::new("a.mp3")), MediaKind::Audio);
        assert_eq!(MediaKind::from_path(Path::new("a.ogg")), MediaKind::Voice);
        assert_eq!(MediaKind::from_path(Path::new("a.opus")), MediaKind::Voice);
        assert_eq!(MediaKind::from_path(Path::new("a.zip")), MediaKind::File);
        assert_eq!(MediaKind::from_path(Path::new("README")), MediaKind::File);
    }

    #[test]
    fn durations_format_as_clock_time() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(7), "0:07");
        assert_eq!(format_duration(42), "0:42");
        assert_eq!(format_duration(180), "3:00");
        assert_eq!(format_duration(3661), "1:01:01");
        assert_eq!(format_duration(-5), "0:00");
        assert_eq!(MediaKind::Voice.label(), "Voice message");
        assert_eq!(MediaKind::VideoNote.label(), "Video message");
        assert_eq!(MediaKind::Audio.label(), "Audio");
    }

    #[test]
    fn media_kind_knows_whether_it_renders_as_an_image() {
        assert!(MediaKind::Photo.is_image());
        assert!(MediaKind::Sticker.is_image());
        assert!(MediaKind::Gif.is_image());
        assert!(!MediaKind::Video.is_image());
        assert!(!MediaKind::Voice.is_image());
        assert!(!MediaKind::Audio.is_image());
        assert!(!MediaKind::File.is_image());
    }

    #[test]
    fn avatar_initials_use_first_and_last_name_parts() {
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("Иван Петров"), "ИП");
        assert_eq!(initials("telegram"), "T");
        assert_eq!(initials("  "), "");
    }

    #[test]
    fn reply_quote_compacts_lines_and_caps_long_text() {
        let target = Message {
            id: 7,
            chat_id: 1,
            sender_id: 2,
            sender_name: "Ada".into(),
            sender_color: 0,
            text: format!("{}\nsecond line", "x".repeat(90)),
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
            reactions: Vec::new(),
            random_id: 0,
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
        };
        let quote = Reply::from_message(&target);

        assert_eq!(quote.id, 7);
        assert_eq!(quote.sender, "Ada");
        assert_eq!(quote.snippet.chars().count(), 81);
        assert!(quote.snippet.ends_with('…'));
    }
}
