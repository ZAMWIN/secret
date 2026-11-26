//! High-level wrapper around `grammers-client`.
//!
//! The UI never calls grammers directly: it works with the plain [`DialogInfo`]
//! and [`MessageInfo`] snapshots produced here.

use anyhow::{Context as _, Result};
use grammers_client::media::Media;
use grammers_client::message::Message;
use grammers_client::session::types::PeerRef;
use grammers_client::{tl, Client};

/// A conversation as shown in the dialog list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogInfo {
    /// Chat title (peer name), or an empty string when unavailable.
    pub title: String,
    /// Number of unread messages reported by Telegram.
    pub unread_count: i32,
    /// Text, or a placeholder, of the last message in the chat.
    pub preview: String,
    /// Reference used to request this chat's message history.
    pub peer: PeerRef,
}

/// A single message as shown in the chat pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageInfo {
    /// Message text, or a placeholder for media-only messages.
    pub text: String,
    /// `true` when the current user sent the message.
    pub is_outgoing: bool,
}

/// Fetch up to `limit` dialogs, most recently active first.
pub async fn list_dialogs(client: &Client, limit: usize) -> Result<Vec<DialogInfo>> {
    let mut dialogs = client.iter_dialogs().limit(limit);
    let mut result = Vec::new();

    while let Some(dialog) = dialogs.next().await.context("fetch dialogs")? {
        result.push(DialogInfo {
            title: dialog.peer().name().unwrap_or_default().to_owned(),
            unread_count: unread_count(&dialog.raw),
            preview: dialog
                .last_message
                .as_ref()
                .map(message_text)
                .unwrap_or_default(),
            peer: dialog.peer_ref(),
        });
    }

    Ok(result)
}

/// Fetch up to `limit` messages from `peer`, oldest first.
pub async fn get_history(
    client: &Client,
    peer: &PeerRef,
    limit: usize,
) -> Result<Vec<MessageInfo>> {
    let mut messages = client.iter_messages(*peer).limit(limit);
    let mut result = Vec::new();

    while let Some(message) = messages.next().await.context("fetch history")? {
        result.push(MessageInfo {
            text: message_text(&message),
            is_outgoing: message.outgoing(),
        });
    }

    // grammers yields newest-first; the chat pane renders top-to-bottom.
    result.reverse();
    Ok(result)
}

/// Read the unread counter out of the raw dialog entry.
fn unread_count(raw: &tl::enums::Dialog) -> i32 {
    match raw {
        tl::enums::Dialog::Dialog(dialog) => dialog.unread_count,
        tl::enums::Dialog::Folder(folder) => {
            folder.unread_muted_messages_count + folder.unread_unmuted_messages_count
        }
        tl::enums::Dialog::Community(_) => 0,
    }
}

/// Label used when a message has no text to display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaLabel {
    Sticker,
    Media,
    None,
}

/// Classify grammers media so the UI can show a stable placeholder.
fn media_label(media: Option<&Media>) -> MediaLabel {
    match media {
        Some(Media::Sticker(_)) => MediaLabel::Sticker,
        Some(_) => MediaLabel::Media,
        None => MediaLabel::None,
    }
}

/// Prefer real text; fall back to a media placeholder when the caption is empty.
fn display_text(text: &str, label: MediaLabel) -> String {
    if !text.is_empty() {
        return text.to_owned();
    }
    match label {
        MediaLabel::Sticker => "[Sticker]".into(),
        MediaLabel::Media => "[Media]".into(),
        MediaLabel::None => String::new(),
    }
}

/// Visible text for one grammers message.
fn message_text(message: &Message) -> String {
    display_text(message.text(), media_label(message.media().as_ref()))
}

#[cfg(test)]
mod tests {
    use grammers_client::tl;

    use super::{display_text, media_label, unread_count, MediaLabel};

    #[test]
    fn text_wins_over_media_placeholder() {
        assert_eq!(display_text("hello", MediaLabel::Sticker), "hello");
        assert_eq!(display_text("caption", MediaLabel::Media), "caption");
    }

    #[test]
    fn media_only_messages_get_placeholders() {
        assert_eq!(display_text("", MediaLabel::Sticker), "[Sticker]");
        assert_eq!(display_text("", MediaLabel::Media), "[Media]");
        assert_eq!(display_text("", MediaLabel::None), "");
    }

    #[test]
    fn absent_media_has_no_label() {
        assert_eq!(media_label(None), MediaLabel::None);
    }

    #[test]
    fn unread_count_comes_from_the_raw_dialog() {
        let raw = tl::enums::Dialog::Dialog(tl::types::Dialog {
            pinned: false,
            unread_mark: false,
            view_forum_as_messages: false,
            peer: tl::enums::Peer::User(tl::types::PeerUser { user_id: 1 }),
            top_message: 10,
            read_inbox_max_id: 8,
            read_outbox_max_id: 10,
            unread_count: 2,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            unread_poll_votes_count: 0,
            notify_settings: tl::enums::PeerNotifySettings::Settings(
                tl::types::PeerNotifySettings {
                    show_previews: None,
                    silent: None,
                    mute_until: None,
                    ios_sound: None,
                    android_sound: None,
                    other_sound: None,
                    stories_muted: None,
                    stories_hide_sender: None,
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: None,
                },
            ),
            pts: None,
            draft: None,
            folder_id: None,
            ttl_period: None,
        });
        assert_eq!(unread_count(&raw), 2);
    }
}
