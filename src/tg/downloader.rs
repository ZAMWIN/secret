//! Download chat photos and static stickers into an on-disk cache.
//!
//! Cache keys are Telegram's globally unique file ids, so the same image is
//! never fetched twice. Downloads land in a temporary file and are renamed
//! only after the whole file arrives.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use grammers_client::media::Media;
use grammers_client::message::Message;
use grammers_client::Client;

#[cfg(test)]
mod tests;

/// Media kinds this client can display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// Compressed JPEG photo.
    Photo,
    /// Static WebP sticker.
    Sticker,
}

impl MediaKind {
    /// File extension used for the cached copy.
    fn extension(self) -> &'static str {
        match self {
            Self::Photo => "jpg",
            Self::Sticker => "webp",
        }
    }
}

/// Plain description of a downloadable message attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaRef {
    /// Telegram file id used as the cache key.
    pub file_id: i64,
    /// How the cached file should be rendered.
    pub kind: MediaKind,
}

/// Identify a supported attachment in a media object.
pub fn media_ref(media: &Media) -> Option<MediaRef> {
    match media {
        Media::Photo(photo) => Some(MediaRef {
            file_id: photo.id(),
            kind: MediaKind::Photo,
        }),
        Media::Sticker(sticker) => Some(MediaRef {
            file_id: sticker.document.id(),
            kind: MediaKind::Sticker,
        }),
        _ => None,
    }
}

/// Identify a supported attachment in a grammers message.
pub fn message_media_ref(message: &Message) -> Option<MediaRef> {
    message.media().as_ref().and_then(media_ref)
}

/// Path of the cached copy of `file_id` inside `cache_dir`.
pub fn cache_path(cache_dir: &Path, file_id: i64, kind: MediaKind) -> PathBuf {
    cache_dir.join(format!("{file_id}.{}", kind.extension()))
}

/// Return the cached path only when the file is already on disk.
pub fn cached_media_path(cache_dir: &Path, file_id: i64, kind: MediaKind) -> Option<PathBuf> {
    let path = cache_path(cache_dir, file_id, kind);
    path.is_file().then_some(path)
}

/// Default media cache directory under the application data directory.
pub fn media_cache_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("tg-rs").join("media"))
}

/// Download a message's photo or sticker unless it is already cached.
///
/// # Errors
///
/// Returns an error for unsupported media, filesystem failures, or a failed
/// MTProto download.
pub async fn download_media(client: &Client, msg: &Message, cache_dir: &Path) -> Result<PathBuf> {
    let media = msg.media().context("message has no media")?;
    download_from_media(client, &media, cache_dir).await
}

async fn download_from_media(client: &Client, media: &Media, cache_dir: &Path) -> Result<PathBuf> {
    let reference = media_ref(media).context("unsupported media kind")?;
    if let Some(path) = cached_media_path(cache_dir, reference.file_id, reference.kind) {
        tracing::debug!(path = ?path, "media cache hit");
        return Ok(path);
    }
    let path = cache_path(cache_dir, reference.file_id, reference.kind);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .context("create media cache directory")?;
    }

    let mut temp_name = path.clone().into_os_string();
    temp_name.push(".part");
    let temp = PathBuf::from(temp_name);
    client
        .download_media(media, &temp)
        .await
        .context("download media")?;
    tokio::fs::rename(&temp, &path)
        .await
        .context("publish downloaded media")?;
    tracing::info!(path = ?path, file_id = reference.file_id, "downloaded media");
    Ok(path)
}
