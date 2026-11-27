//! Bounded raster decoding for UI snapshots, performed off the UI thread.

use std::io::{Cursor, Read as _};
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

pub const AVATAR_EDGE: u32 = 40;
pub const PREVIEW_EDGE: u32 = 128;
pub const LIGHTBOX_EDGE: u32 = 1440;
const INPUT_LIMIT: u64 = 16 * 1024 * 1024;
static DECODERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Clone, PartialEq, Eq)]
pub struct Pixels {
    width: u32,
    height: u32,
    bytes: std::sync::Arc<[u8]>,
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

pub fn to_image(pixels: Option<&Pixels>) -> Image {
    pixels.map_or_else(Image::default, |pixels| {
        Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &pixels.bytes,
            pixels.width,
            pixels.height,
        ))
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
    Ok(Pixels {
        width: resized.width(),
        height: resized.height(),
        bytes: resized.into_raw().into(),
    })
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
        assert_eq!((pixels.width, pixels.height), (128, 64));
        assert_eq!(&pixels.bytes[..4], &[80, 10, 40, 255]);
        Ok(())
    }
}
