//! Prepare clipboard photos off the UI thread and own temporary upload files.

use crate::model::RasterImage;
use anyhow::{ensure, Result};
use image::ImageEncoder as _;
use std::{io::Write as _, path::PathBuf, sync::Arc};

/// In-memory until explicitly sent. Debug output excludes clipboard bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Photo {
    pub preview: Arc<RasterImage>,
    pub(crate) width: i32,
    pub(crate) height: i32,
    png: Arc<[u8]>,
}

impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Photo([redacted])")
    }
}

impl Photo {
    /// Prepare a PNG and a separate display raster within TDLib photo limits.
    /// # Errors
    /// Returns an error for unsupported dimensions, invalid pixels or oversized PNGs.
    pub fn from_rgba(width: usize, height: usize, bytes: Vec<u8>) -> Result<Self> {
        ensure!(
            width.min(height) > 0
                && width.saturating_add(height) <= 10_000
                && width.max(height) <= 20 * width.min(height),
            "unsupported photo dimensions"
        );
        ensure!(bytes.len() == width * height * 4, "invalid clipboard image");
        let width = u32::try_from(width)?;
        let height = u32::try_from(height)?;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &bytes,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )?;
        ensure!(png.len() <= 10_000_000, "photo too large");
        let raster = image::RgbaImage::from_raw(width, height, bytes)
            .ok_or_else(|| anyhow::anyhow!("invalid image"))?;
        let raster = if width.max(height) > 720 {
            image::DynamicImage::ImageRgba8(raster)
                .thumbnail(720, 720)
                .into_rgba8()
        } else {
            raster
        };
        let preview = Arc::new(RasterImage {
            width: raster.width(),
            height: raster.height(),
            rgba: raster.into_raw().into(),
        });
        Ok(Self {
            preview,
            width: i32::try_from(width)?,
            height: i32::try_from(height)?,
            png: png.into(),
        })
    }

    pub(crate) fn write(&self) -> Result<Temporary> {
        let path =
            std::env::temp_dir().join(format!("tg-photo-{:032x}.png", rand::random::<u128>()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&path)?;
        let temporary = Temporary { path };
        let result = file.write_all(&self.png);
        drop(file);
        result?;
        Ok(temporary)
    }
}

/// Keep the source alive while TDLib still has a pending upload.
pub(crate) struct Temporary {
    pub path: PathBuf,
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if std::fs::remove_file(&self.path).is_err() {
            tracing::warn!("temporary photo cleanup failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_bad_lengths_and_bound_preview_and_upload() {
        assert!(Photo::from_rgba(0, 0, vec![]).is_err());
        assert!(Photo::from_rgba(3, 2, vec![0; 23]).is_err());
        assert!(Photo::from_rgba(21, 1, vec![0; 84]).is_err());
        let photo = Photo::from_rgba(800, 400, vec![255; 800 * 400 * 4]).expect("rgba");
        assert_eq!((photo.preview.width, photo.preview.height), (720, 360));
        let file = photo.write().expect("temporary file");
        let path = file.path.clone();
        let image = image::open(&path).expect("valid png");
        assert_eq!((image.width(), image.height()), (800, 400));
        drop(file);
        assert!(!path.exists());
    }
}
