//! Bounded raster decoding for UI snapshots, performed off the UI thread.
//!
//! The Slint-specific `to_image` bridge was removed with the legacy shell;
//! this crate now returns a plain RGBA buffer that any renderer can adopt.

use std::io::{Cursor, Read as _};
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use tokio::sync::{Semaphore, SemaphorePermit};

pub const AVATAR_EDGE: u32 = 40;
const PREVIEW_EDGE: u32 = 320;
const LIGHTBOX_EDGE: u32 = 1440;
const INPUT_LIMIT: u64 = 16 * 1024 * 1024;
static DECODERS: Semaphore = Semaphore::const_new(1);
static PREVIEW_QUEUE: Semaphore = Semaphore::const_new(32);
static LIGHTBOX_QUEUE: Semaphore = Semaphore::const_new(1);

/// Decoded RGBA pixels with their dimensions.
#[derive(Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pixels")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// Size class used for download and queue selection.
pub enum MediaSize {
    Preview,
    Lightbox,
}

impl MediaSize {
    fn queue(&self) -> &'static Semaphore {
        match self {
            Self::Preview => &PREVIEW_QUEUE,
            Self::Lightbox => &LIGHTBOX_QUEUE,
        }
    }
}

/// Keep a queue slot assigned until the consumer drops the decoded result.
#[derive(Debug)]
pub struct MediaPixels {
    pub pixels: Pixels,
    _slot: SemaphorePermit<'static>,
}

impl MediaPixels {
    /// Return the decoded pixels and release the preview queue slot.
    #[must_use]
    pub fn into_pixels(self) -> Pixels {
        self.pixels
    }
}

/// Load a media file with a bounded queue slot.
///
/// # Errors
/// Fails if the media cannot be read or decoded.
pub async fn load_media(path: PathBuf, size: MediaSize) -> Result<MediaPixels> {
    let slot = size.queue().acquire().await.context("media queue closed")?;
    let edge = match size {
        MediaSize::Preview => PREVIEW_EDGE,
        MediaSize::Lightbox => LIGHTBOX_EDGE,
    };
    let pixels = load(path, edge).await?;
    Ok(MediaPixels {
        pixels,
        _slot: slot,
    })
}

/// Decode one file off the worker thread with input and allocation limits.
///
/// # Errors
/// Fails on file, image decoding, or blocking task errors.
pub async fn load(path: PathBuf, edge: u32) -> Result<Pixels> {
    let permit = DECODERS.acquire().await.context("decoder closed")?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(INPUT_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() as u64 <= INPUT_LIMIT,
            "image file exceeds decode limit"
        );
        decode(bytes, edge)
    })
    .await?
}

pub(crate) fn decode(bytes: Vec<u8>, edge: u32) -> Result<Pixels> {
    let format = image::guess_format(&bytes)?;
    if format == image::ImageFormat::WebP {
        anyhow::ensure!(
            bytes.get(12..16) != Some(b"VP8X") || bytes.get(20).is_some_and(|flags| flags & 2 == 0),
            "animated WebP sticker is unsupported"
        );
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2560);
    limits.max_image_height = Some(2560);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode()?;
    let resized = if decoded.width() > edge || decoded.height() > edge {
        decoded.thumbnail(edge, edge).into_rgba8()
    } else {
        decoded.into_rgba8()
    };
    // Zero-size results must never reach an image handle: tiny-skia's
    // raster cache panics on them ("Image should be allocated").
    anyhow::ensure!(
        resized.width() > 0 && resized.height() > 0,
        "decoded image is empty"
    );
    Ok(Pixels {
        width: resized.width(),
        height: resized.height(),
        bytes: resized.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_truncated_inputs_are_decode_errors() {
        assert!(decode(Vec::new(), 128).is_err());
        assert!(decode(vec![0u8; 32], 128).is_err());
    }

    #[test]
    fn a_large_image_is_downsampled_without_upscaling() -> anyhow::Result<()> {
        let source = image::RgbaImage::from_pixel(400, 200, image::Rgba([80, 10, 40, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        source.write_to(&mut png, image::ImageFormat::Png)?;
        let pixels = decode(png.into_inner(), 128)?;
        assert_eq!((pixels.width, pixels.height), (128, 64));
        assert_eq!(&pixels.bytes[..4], &[80, 10, 40, 255]);
        Ok(())
    }

    #[tokio::test]
    async fn queued_lightbox_pixels_hold_their_slot_until_dropped() -> anyhow::Result<()> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(LIGHTBOX_EDGE, LIGHTBOX_EDGE)
            .write_to(&mut png, image::ImageFormat::Png)?;
        let frame = MediaPixels {
            pixels: decode(png.into_inner(), LIGHTBOX_EDGE)?,
            _slot: MediaSize::Lightbox.queue().acquire().await?,
        };
        assert_eq!(frame.pixels.bytes.len(), 4 * 1440 * 1440);
        assert!(MediaSize::Lightbox.queue().try_acquire().is_err());
        drop(frame);
        assert!(MediaSize::Lightbox.queue().try_acquire().is_ok());
        Ok(())
    }
}
