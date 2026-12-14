//! Message-level protocol actions used by the chat pane.
//!
//! The UI never calls `grammers` directly: every action here takes plain
//! snapshots (`PeerRef`, ids, paths) and returns failures as `anyhow::Error`.

use std::path::Path;

use anyhow::{Context as _, Result};
use grammers_client::message::InputMessage;
use grammers_client::session::types::{PeerKind, PeerRef};
use grammers_client::{tl, Client};

use super::client::message_info;
use super::downloader::DownloadableMessage;
use super::MessageInfo;

mod upload;

/// Extensions Telegram accepts as an inline photo rather than a document.
const PHOTO_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "gif"];

/// Whether `path` should be uploaded as a photo (instead of a document).
#[must_use]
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
pub async fn send_file(
    client: &Client,
    peer: PeerRef,
    path: &Path,
    caption: String,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    mut progress: impl FnMut(UploadProgress) + Unpin,
) -> Result<Option<grammers_client::message::Message>> {
    let uploaded = tokio::select! {
        biased;
        _ = &mut cancel => return Ok(None),
        result = upload::upload(client, path, |percent| progress(UploadProgress::Reading(percent))) => result?,
    };
    progress(UploadProgress::Sending);
    let input = InputMessage::new().text(caption);
    let input = if is_photo(path) {
        input.photo(uploaded)
    } else {
        input.document(uploaded)
    };
    let sent = Box::pin(client.send_message(peer, input))
        .await
        .context("send attachment")?;
    Ok(Some(sent))
}

/// Upload byte progress followed by the final Telegram send request.
pub enum UploadProgress {
    Reading(i32),
    Sending,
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

/// Delete messages for everyone when `revoke` is set, or only for this account.
///
/// # Errors
///
/// Returns an error when Telegram refuses the deletion.
pub async fn delete_messages(
    client: &Client,
    peer: &PeerRef,
    ids: &[i32],
    revoke: bool,
) -> Result<()> {
    if revoke {
        client
            .delete_messages(*peer, ids)
            .await
            .context("delete messages")?;
    } else {
        anyhow::ensure!(
            peer.id.kind() != PeerKind::Channel,
            "channel messages can only be deleted for everyone"
        );
        client
            .invoke(&tl::functions::messages::DeleteMessages {
                revoke,
                id: ids.to_vec(),
            })
            .await
            .context("delete messages for this account")?;
    }
    Ok(())
}

/// Mark every message in `peer` as read.
///
/// # Errors
///
/// Returns an error when Telegram refuses the read update.
/// Mark a dialog read up to `max_id` only.
///
/// Opening a chat should not clear messages that arrived after the visible
/// page, so the UI passes the newest id it actually loaded. `0` means all.
pub async fn mark_as_read_up_to(client: &Client, peer: &PeerRef, max_id: i64) -> Result<()> {
    let max_id = read_max_id(max_id);
    if peer.id.kind() == PeerKind::Channel {
        client
            .invoke(&tl::functions::channels::ReadHistory {
                channel: (*peer).into(),
                max_id,
            })
            .await
            .context("mark channel as read")?;
    } else {
        client
            .invoke(&tl::functions::messages::ReadHistory {
                peer: (*peer).into(),
                max_id,
            })
            .await
            .context("mark chat as read")?;
    }
    Ok(())
}

/// Clamp a UI message id into the protocol's `i32` range.
fn read_max_id(id: i64) -> i32 {
    i32::try_from(id.max(0)).unwrap_or(i32::MAX)
}

/// Forward one accepted message, preserving its attribution and media.
///
/// The second value is the opaque download handle for the forwarded copy, so
/// its preview can still be fetched even though it is not in a history page.
///
/// # Errors
/// Returns the error from the forwarding request.
pub async fn forward_message(
    client: &Client,
    source: PeerRef,
    target: PeerRef,
    id: i32,
) -> Result<Option<(MessageInfo, DownloadableMessage)>> {
    let messages = client
        .forward_messages(target, &[id], source)
        .await
        .context("forward message")?;
    Ok(messages.into_iter().flatten().next().map(|message| {
        let info = message_info(&message, 0);
        (info, DownloadableMessage::from_message(message))
    }))
}

/// Move a chat into or out of Telegram's archive.
///
/// # Errors
/// Fails if the server rejects the archive change.
pub async fn archive_dialog(client: &Client, peer: PeerRef, archive: bool) -> Result<()> {
    let request = tl::functions::folders::EditPeerFolders {
        folder_peers: vec![tl::types::InputFolderPeer {
            peer: peer.into(),
            folder_id: i32::from(archive),
        }
        .into()],
    };
    client.invoke(&request).await.context("move chat")?;
    Ok(())
}

/// Set the chat's main-list or archive pin on Telegram.
///
/// # Errors
/// Fails if the server rejects the pin change.
pub async fn pin_dialog(client: &Client, peer: PeerRef, pinned: bool) -> Result<()> {
    let request = tl::functions::messages::ToggleDialogPin {
        pinned,
        peer: tl::types::InputDialogPeer { peer: peer.into() }.into(),
    };
    anyhow::ensure!(
        client.invoke(&request).await.context("change pin")?,
        "Telegram did not change the pin"
    );
    Ok(())
}

/// Publish one composer activity notification; the worker throttles calls.
pub async fn send_typing(client: &Client, peer: PeerRef) {
    let request = tl::functions::messages::SetTyping {
        peer: peer.into(),
        top_msg_id: None,
        action: tl::enums::SendMessageAction::SendMessageTypingAction,
    };
    if let Err(err) = client.invoke(&request).await {
        tracing::debug!(error = %err, "typing notification failed");
    }
}

/// Set or clear the logged-in account's emoji reaction on one message.
///
/// # Errors
///
/// Returns an error when Telegram rejects the reaction.
pub async fn send_reaction(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
    emoji: &str,
) -> Result<()> {
    client
        .send_reactions(peer, message_id, emoji)
        .await
        .context("send reaction")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{is_photo, read_max_id};

    #[test]
    fn read_ids_are_clamped_to_the_protocol_range() {
        assert_eq!(read_max_id(-5), 0);
        assert_eq!(read_max_id(42), 42);
        assert_eq!(read_max_id(i64::MAX), i32::MAX);
    }

    #[test]
    fn photos_and_documents_are_distinguished_by_extension() {
        assert!(is_photo(Path::new("holiday.JPG")));
        assert!(is_photo(Path::new("sticker.webp")));
        assert!(!is_photo(Path::new("notes.pdf")));
        assert!(!is_photo(Path::new("no-extension")));
    }
}
