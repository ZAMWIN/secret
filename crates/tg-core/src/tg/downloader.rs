//! Download chat photos and static stickers into an on-disk cache.
//!
//! Cache keys are Telegram's globally unique file ids, so the same image is
//! never fetched twice. Downloads land in a temporary file and are renamed
//! only after the whole file arrives.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _, Result};
use grammers_client::media::{Downloadable, Media, Photo, PhotoSize};
use grammers_client::message::Message;
use grammers_client::Client;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::Semaphore;

use super::pixels::{self, MediaSize, Pixels};

mod cache;

/// Media this client can never render, such as an animated sticker.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct UnsupportedMedia(pub String);

/// A cached attachment whose bytes cannot be decoded into a preview.
///
/// Retrying the same file cannot fix this, so callers must not use the normal
/// short retry cooldown.
#[derive(Debug, thiserror::Error)]
#[error("media preview could not be decoded")]
pub struct UndecodableMedia;

/// Reject attachments that will never produce a decodable preview.
fn unsupported(media: &Media) -> Option<UnsupportedMedia> {
    match media {
        Media::Sticker(sticker) if sticker.is_animated() => {
            Some(UnsupportedMedia("animated sticker".into()))
        }
        _ => None,
    }
}

/// Maximum number of media files downloaded at the same time.
pub const MAX_CONCURRENT_DOWNLOADS: usize = 3;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Shared limiter; extra downloads queue instead of flooding the DC.
static DOWNLOAD_LIMIT: Semaphore = Semaphore::const_new(MAX_CONCURRENT_DOWNLOADS);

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
    const fn extension(self) -> &'static str {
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
    /// Dimensions reported by Telegram, when available.
    pub dimensions: Option<(u32, u32)>,
}

/// Opaque grammers message retained for an asynchronous media download.
#[derive(Debug, Clone)]
pub struct DownloadableMessage(Message);

impl DownloadableMessage {
    /// Wrap a grammers message so it can be downloaded later.
    #[must_use]
    pub const fn from_message(message: Message) -> Self {
        Self(message)
    }

    /// Return the Telegram message identifier.
    #[must_use]
    pub fn id(&self) -> i32 {
        self.0.id()
    }

    /// Download and normalize this message's attachment for feed rendering.
    ///
    /// # Errors
    ///
    /// Returns an error when the attachment cannot be downloaded or cached.
    pub async fn download_preview(&self, client: &Client, cache_dir: &Path) -> Result<PathBuf> {
        download_media_preview(client, &self.0, cache_dir).await
    }

    /// Download and decode a bounded high-resolution photo for the lightbox.
    ///
    /// # Errors
    ///
    /// Returns an error when the message is not a photo or download/decode fails.
    pub async fn download_lightbox(&self, client: &Client, cache_dir: &Path) -> Result<Pixels> {
        let path = download_full_photo(client, &self.0, cache_dir).await?;
        let pixels = pixels::load_media(path, MediaSize::Lightbox).await?;
        Ok(pixels.into_pixels())
    }
}

/// Identify a supported attachment in a media object.
#[must_use]
pub fn media_ref(media: &Media) -> Option<MediaRef> {
    match media {
        // A photo without usable sizes has no id to cache and `Photo::id()`
        // would unwrap a missing raw photo in grammers.
        Media::Photo(photo) if photo.thumbs().is_empty() => None,
        Media::Photo(photo) => Some(MediaRef {
            file_id: photo.id(),
            kind: MediaKind::Photo,
            dimensions: photo_dimensions(photo),
        }),
        Media::Sticker(sticker) => Some(MediaRef {
            file_id: sticker.document.id(),
            kind: MediaKind::Sticker,
            dimensions: sticker
                .document
                .resolution()
                .and_then(|(width, height)| dimensions(width, height)),
        }),
        _ => None,
    }
}

fn dimensions(width: i32, height: i32) -> Option<(u32, u32)> {
    Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
}

fn photo_dimensions(photo: &Photo) -> Option<(u32, u32)> {
    photo
        .thumbs()
        .into_iter()
        .filter_map(|size| match size {
            PhotoSize::Size(size) => dimensions(size.width, size.height),
            PhotoSize::Cached(size) => dimensions(size.width, size.height),
            PhotoSize::Progressive(size) => dimensions(size.width, size.height),
            PhotoSize::Empty(_) | PhotoSize::Stripped(_) | PhotoSize::Path(_) => None,
        })
        .min_by_key(|(width, height)| width.saturating_mul(*height))
}

/// Identify a supported attachment in a grammers message.
pub fn message_media_ref(message: &Message) -> Option<MediaRef> {
    message.media().as_ref().and_then(media_ref)
}

/// Path of the cached copy of `file_id` inside `cache_dir`.
#[must_use]
pub fn cache_path(cache_dir: &Path, file_id: i64, kind: MediaKind) -> PathBuf {
    cache_dir.join(format!("{file_id}.{}", kind.extension()))
}

/// Path of the small thumbnail cached for a photo.
#[must_use]
pub fn thumb_path(cache_dir: &Path, file_id: i64) -> PathBuf {
    cache_dir.join(format!("{file_id}_thumb.jpg"))
}

/// Path of the normalized, size-limited feed preview for a media file.
#[must_use]
pub fn preview_path(cache_dir: &Path, file_id: i64) -> PathBuf {
    cache_dir.join(format!("{file_id}_preview.png"))
}

/// Return the normalized feed preview only when it is already cached.
#[must_use]
pub fn cached_preview_path(cache_dir: &Path, file_id: i64) -> Option<PathBuf> {
    let path = preview_path(cache_dir, file_id);
    cache::hit(&path).then_some(path)
}

/// Path of the high-resolution copy cached for the lightbox.
#[must_use]
pub fn full_path(cache_dir: &Path, file_id: i64) -> PathBuf {
    cache_dir.join(format!("{file_id}_full.jpg"))
}

/// Return the cached high-resolution photo, if it has already been downloaded.
#[must_use]
pub fn cached_full_path(cache_dir: &Path, file_id: i64) -> Option<PathBuf> {
    let path = full_path(cache_dir, file_id);
    cache::hit(&path).then_some(path)
}

/// Return the cached path only when the file is already on disk.
///
/// Photos prefer their thumbnail: the feed never needs the original file.
#[must_use]
pub fn cached_media_path(cache_dir: &Path, file_id: i64, kind: MediaKind) -> Option<PathBuf> {
    if kind == MediaKind::Photo {
        let thumb = thumb_path(cache_dir, file_id);
        if cache::hit(&thumb) {
            return Some(thumb);
        }
    }
    let path = cache_path(cache_dir, file_id, kind);
    cache::hit(&path).then_some(path)
}

/// True for thumbnail variants whose payload is a decodable raster image.
///
/// `PhotoPathSize` ("j") carries a vector outline, not a JPEG, so downloading
/// it and handing the bytes to the image decoder always fails. `Empty` has no
/// payload at all. Both must never be chosen as a feed preview.
const fn is_raster_thumb(size: &PhotoSize) -> bool {
    matches!(
        size,
        PhotoSize::Size(_)
            | PhotoSize::Cached(_)
            | PhotoSize::Progressive(_)
            | PhotoSize::Stripped(_)
    )
}

/// Smallest photo size that can still be decoded and drawn in the feed.
#[must_use]
pub fn smallest_thumb(photo: &Photo) -> Option<PhotoSize> {
    let mut sizes = photo.thumbs();
    sizes.retain(|size| size.size() > 0 && is_raster_thumb(size));
    sizes.sort_by_key(|size| {
        let preferred = matches!(size.photo_type().as_str(), "m" | "s");
        (size.size(), !preferred)
    });
    sizes.into_iter().next()
}

/// Largest photo size that can be decoded and drawn in the lightbox.
#[must_use]
pub fn largest_thumb(photo: &Photo) -> Option<PhotoSize> {
    photo
        .thumbs()
        .into_iter()
        .filter(|size| size.size() > 0)
        .max_by_key(grammers_client::media::PhotoSize::size)
}

/// Default media cache directory under the application data directory.
///
/// Resolved once per process: every message snapshot asks for it, and
/// `dirs::data_dir` reaches the OS each time.
pub fn media_cache_dir() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| dirs::data_dir().map(|dir| dir.join("tg-rs").join("media")))
        .clone()
}

/// Remove interrupted downloads and enforce cache headroom before use.
///
/// # Errors
/// Fails if the cache directory cannot be prepared.
pub async fn prepare_media_cache() -> Result<()> {
    let dir = media_cache_dir().context("no media cache directory")?;
    cache::prepare(dir).await
}

/// Clear cached attachments and avatar files without touching the session.
///
/// # Errors
/// Fails when cache inspection or deletion fails.
pub async fn clear_media_cache() -> Result<usize> {
    let dir = media_cache_dir().context("no media cache directory")?;
    cache::clear(&dir).await.context("clear media cache")
}

/// Sum regular files in the flat attachment cache.
///
/// # Errors
/// Fails if the cache cannot be measured.
pub async fn media_cache_size() -> Result<u64> {
    let dir = media_cache_dir().context("no media cache directory")?;
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err.into()),
    };
    let mut size: u64 = 0;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_type().await?.is_file() {
            match entry.metadata().await {
                Ok(metadata) => size = size.saturating_add(metadata.len()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
    Ok(size)
}

/// Download a message's photo or sticker unless it is already cached.
///
/// # Errors
///
/// Returns an error for unsupported media, filesystem failures, or a failed
/// `MTProto` download.
pub async fn download_media(client: &Client, msg: &Message, cache_dir: &Path) -> Result<PathBuf> {
    let media = msg.media().context("message has no media")?;
    if let Some(error) = unsupported(&media) {
        return Err(error.into());
    }
    download_from_media(client, &media, cache_dir).await
}

/// Download and normalize a photo or sticker for safe, bounded feed rendering.
///
/// The returned PNG is decoded off-thread and capped to the preview size before
/// the renderer reads it.
///
/// # Errors
///
/// Returns an error when the media cannot be downloaded, decoded, or cached.
pub async fn download_media_preview(
    client: &Client,
    msg: &Message,
    cache_dir: &Path,
) -> Result<PathBuf> {
    let media = msg.media().context("message has no media")?;
    if let Some(error) = unsupported(&media) {
        return Err(error.into());
    }
    let reference = media_ref(&media).context("unsupported media kind")?;
    let target = preview_path(cache_dir, reference.file_id);
    if cache::hit(&target) {
        return Ok(target);
    }

    let source = download_from_media(client, &media, cache_dir).await?;
    let Ok(decoded) = pixels::load_media(source.clone(), MediaSize::Preview).await else {
        // The bytes are not decodable, so re-downloading them cannot
        // help. Drop the file and let a much later, explicit retry get
        // fresh bytes.
        if let Err(remove) = tokio::fs::remove_file(&source).await {
            tracing::debug!(%remove, "could not drop undecodable media");
        }
        return Err(UndecodableMedia.into());
    };
    let encoded = tokio::task::spawn_blocking(move || encode_preview(decoded.into_pixels()))
        .await
        .context("join media preview encoder")??;
    cache::populate(&target, |temporary| async move {
        tokio::fs::write(temporary, encoded)
            .await
            .context("write normalized media preview")
    })
    .await?;
    Ok(target)
}

fn encode_preview(pixels: Pixels) -> Result<Vec<u8>> {
    let image = image::RgbaImage::from_raw(pixels.width, pixels.height, pixels.bytes)
        .context("invalid decoded preview dimensions")?;
    let mut encoded = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image).write_to(&mut encoded, image::ImageFormat::Png)?;
    Ok(encoded.into_inner())
}

async fn download_from_media(client: &Client, media: &Media, cache_dir: &Path) -> Result<PathBuf> {
    let reference = media_ref(media).context("unsupported media kind")?;
    if let Some(path) = cached_media_path(cache_dir, reference.file_id, reference.kind) {
        tracing::debug!(file_id = reference.file_id, "media cache hit");
        return Ok(path);
    }
    let thumb = match media {
        Media::Photo(photo) => smallest_thumb(photo),
        _ => None,
    };
    let path = if thumb.is_some() {
        thumb_path(cache_dir, reference.file_id)
    } else {
        cache_path(cache_dir, reference.file_id, reference.kind)
    };
    match thumb {
        Some(thumb) => fetch_to_cache(client, &thumb, &path).await?,
        None => fetch_to_cache(client, media, &path).await?,
    }
    tracing::debug!(file_id = reference.file_id, "downloaded media");
    Ok(path)
}

/// Download the highest-resolution size of a photo into `<id>_full.jpg`.
///
/// This runs in the background after the feed preview is visible, so the
/// lightbox can show a crisp image without delaying the chat pane.
///
/// # Errors
///
/// Returns an error when the message has no photo, no usable size exists, or
/// the download or cache write fails.
pub async fn download_full_photo(
    client: &Client,
    msg: &Message,
    cache_dir: &Path,
) -> Result<PathBuf> {
    let media = msg.media().context("message has no media")?;
    let Media::Photo(photo) = &media else {
        bail!("full-size download is only available for photos");
    };
    let id = photo.id();
    let path = full_path(cache_dir, id);
    if cache::hit(&path) {
        tracing::debug!(file_id = id, "full photo cache hit");
        return Ok(path);
    }
    let size = largest_thumb(photo).context("photo has no usable size")?;
    fetch_to_cache(client, &size, &path).await?;
    tracing::debug!(file_id = id, "downloaded full photo");
    Ok(path)
}

/// Fetch one downloadable into a temporary file, then publish it atomically.
pub(super) async fn fetch_to_cache<D: Downloadable + Sync>(
    client: &Client,
    item: &D,
    path: &Path,
) -> Result<()> {
    cache::populate(path, |temporary| async move {
        // Unlike download_media's large-file path, the iterator owns all work;
        // cancelling this future also stops further requests for the file.
        let mut download = client.iter_download(item);
        let mut file = tokio::fs::File::create_new(temporary).await?;
        let mut total = 0u64;
        while let Some(chunk) = download.next().await.context("download media chunk")? {
            total = total.saturating_add(chunk.len() as u64);
            anyhow::ensure!(total <= MAX_FILE_BYTES, "image exceeds the per-file limit");
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        Ok(())
    })
    .await
}
