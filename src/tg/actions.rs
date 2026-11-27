//! Message-level protocol actions used by the chat pane.
//!
//! The UI never calls `grammers` directly: every action here takes plain
//! snapshots (`PeerRef`, ids, paths) and returns failures as `anyhow::Error`.

use std::path::Path;

use anyhow::{Context as _, Result};
use grammers_client::message::InputMessage;
use grammers_client::session::types::PeerRef;
use grammers_client::Client;

use super::client::message_info;
use super::MessageInfo;

/// Extensions Telegram accepts as an inline photo rather than a document.
const PHOTO_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "gif"];

/// Whether `path` should be uploaded as a photo (instead of a document).
pub fn is_photo(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            PHOTO_EXTENSIONS
                .iter()
                .any(|photo| photo.eq_ignore_ascii_case(extension))
        })
}

/// Upload a local file and send it as a photo or document.
///
/// # Errors
///
/// Returns an error when the file cannot be uploaded or Telegram rejects it.
pub async fn send_file(client: &Client, peer: &PeerRef, path: &Path) -> Result<MessageInfo> {
    let uploaded = client
        .upload_file(path)
        .await
        .context("upload attachment")?;
    let input = if is_photo(path) {
        InputMessage::new().photo(uploaded)
    } else {
        InputMessage::new().document(uploaded)
    };
    let sent = client
        .send_message(*peer, input)
        .await
        .context("send attachment")?;
    Ok(message_info(&sent, 0))
}

/// Send a text message as a reply to an existing message.
///
/// # Errors
///
/// Returns an error when Telegram refuses the message or reply target.
pub async fn send_reply(
    client: &Client,
    peer: &PeerRef,
    text: &str,
    reply_to: i32,
) -> Result<MessageInfo> {
    let sent = client
        .send_message(
            *peer,
            InputMessage::new().text(text).reply_to(Some(reply_to)),
        )
        .await
        .context("send reply")?;
    Ok(message_info(&sent, 0))
}

/// Replace the text of an already sent message.
///
/// # Errors
///
/// Returns an error when the message is absent or cannot be edited.
pub async fn edit_message(
    client: &Client,
    peer: &PeerRef,
    message_id: i32,
    text: &str,
) -> Result<()> {
    client
        .edit_message(*peer, message_id, text)
        .await
        .context("edit message")?;
    Ok(())
}

/// Delete messages for both sides of the conversation.
///
/// # Errors
///
/// Returns an error when Telegram refuses the deletion.
pub async fn delete_messages(client: &Client, peer: &PeerRef, ids: &[i32]) -> Result<()> {
    client
        .delete_messages(*peer, ids)
        .await
        .context("delete messages")?;
    Ok(())
}

/// Mark every message in `peer` as read.
///
/// # Errors
///
/// Returns an error when Telegram refuses the read update.
pub async fn mark_as_read(client: &Client, peer: &PeerRef) -> Result<()> {
    client.mark_as_read(*peer).await.context("mark as read")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::is_photo;

    #[test]
    fn photos_and_documents_are_distinguished_by_extension() {
        assert!(is_photo(Path::new("holiday.JPG")));
        assert!(is_photo(Path::new("sticker.webp")));
        assert!(!is_photo(Path::new("notes.pdf")));
        assert!(!is_photo(Path::new("no-extension")));
    }
}
