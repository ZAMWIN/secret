//! Bounded raster decoding for UI snapshots, performed off the UI thread.

use std::io::{Cursor, Read as _};
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use tokio::sync::{Semaphore, SemaphorePermit};

pub const AVATAR_EDGE: u32 = 40;
const PREVIEW_EDGE: u32 = 128;
const LIGHTBOX_EDGE: u32 = 1440;
const INPUT_LIMIT: u64 = 16 * 1024 * 1024;
static DECODERS: Semaphore = Semaphore::const_new(1);
static PREVIEW_QUEUE: Semaphore = Semaphore::const_new(32);
static LIGHTBOX_QUEUE: Semaphore = Semaphore::const_new(1);

#[derive(Clone)]
pub struct Pixels(SharedPixelBuffer<Rgba8Pixel>);

impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        self.0.width() == other.0.width()
            && self.0.height() == other.0.height()
            && self.0.as_bytes() == other.0.as_bytes()
    }
}

impl Eq for Pixels {}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pixels")
            .field("width", &self.0.width())
            .field("height", &self.0.height())
            .finish_non_exhaustive()
    }
}

pub fn to_image(pixels: Option<&Pixels>) -> Image {
    pixels.map_or_else(Image::default, |pixels| Image::from_rgba8(pixels.0.clone()))
}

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

/// Keep a queue slot assigned until the UI consumes or drops the decoded result.
#[derive(Debug)]
pub struct MediaPixels {
    pub pixels: Pixels,
    _slot: SemaphorePermit<'static>,
}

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
    Ok(Pixels(SharedPixelBuffer::clone_from_slice(
        resized.as_raw(),
        resized.width(),
        resized.height(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_image_is_downsampled_without_upscaling() -> anyhow::Result<()> {
        let source = image::RgbaImage::from_pixel(400, 200, image::Rgba([80, 10, 40, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        source.write_to(&mut png, image::ImageFormat::Png)?;
        let pixels = decode(png.into_inner(), 128)?;
        assert_eq!((pixels.0.width(), pixels.0.height()), (128, 64));
        assert_eq!(&pixels.0.as_bytes()[..4], &[80, 10, 40, 255]);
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
        assert_eq!(frame.pixels.0.as_bytes().len(), 4 * 1440 * 1440);
        let image = to_image(Some(&frame.pixels));
        let shown = image.to_rgba8().context("displayed RGBA buffer")?;
        assert_eq!(
            shown.as_bytes().as_ptr(),
            frame.pixels.0.as_bytes().as_ptr()
        );
        assert!(MediaSize::Lightbox.queue().try_acquire().is_err());
        drop(frame);
        assert!(MediaSize::Lightbox.queue().try_acquire().is_ok());
        Ok(())
    }
}
