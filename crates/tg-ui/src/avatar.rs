//! Reuse masked avatars and plain image IDs without retaining discarded previews.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Weak};

use iced::advanced::{graphics::core::Bytes, image::Id};
use iced::widget::image;
use tg_app::model::RasterImage;

/// Upper bound on retained avatars, above the app-level sender cap.
const CACHE_CAP: usize = 512;

struct Entry {
    image: Arc<RasterImage>,
    handle: image::Handle,
}

#[derive(Default)]
struct Cache {
    order: VecDeque<usize>,
    entries: HashMap<usize, Entry>,
}

impl Cache {
    fn handle(&mut self, image: &Arc<RasterImage>) -> image::Handle {
        let key = Arc::as_ptr(image) as usize;
        if let Some(entry) = self.entries.get(&key) {
            if Arc::ptr_eq(&entry.image, image) {
                return entry.handle.clone();
            }
        }
        let pixels = circular_mask(&image.rgba, image.width, image.height);
        let handle = image::Handle::from_rgba(image.width, image.height, pixels);
        self.entries.insert(
            key,
            Entry {
                image: Arc::clone(image),
                handle: handle.clone(),
            },
        );
        self.order.push_back(key);
        while self.entries.len() > CACHE_CAP {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        handle
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
    static PLAIN: RefCell<HashMap<usize, (Weak<RasterImage>, Id)>> = RefCell::new(HashMap::new());
    static PORTRAIT: RefCell<Option<Entry>> = const { RefCell::new(None) };
}

/// Keep the large profile image out of the sidebar LRU.
pub(crate) fn portrait(image: &Arc<RasterImage>) -> image::Handle {
    PORTRAIT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(entry) = slot.as_ref().filter(|e| Arc::ptr_eq(&e.image, image)) {
            return entry.handle.clone();
        }
        let pixels = circular_mask(&image.rgba, image.width, image.height);
        let handle = image::Handle::from_rgba(image.width, image.height, pixels);
        *slot = Some(Entry {
            image: Arc::clone(image),
            handle: handle.clone(),
        });
        handle
    })
}

/// Clear the corners of a square avatar so it renders round on every
/// renderer (tiny-skia ignores the image widget's `border_radius`).
/// Buffers whose length does not match the dimensions pass through
/// untouched (the decoder never produces those).
fn circular_mask(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut masked = rgba.to_vec();
    let (width, height) = (width as usize, height as usize);
    if width == 0 || height == 0 || masked.len() != width.saturating_mul(height).saturating_mul(4) {
        return masked;
    }
    let center_x = (width - 1) as f32 / 2.0;
    let center_y = (height - 1) as f32 / 2.0;
    let radius = (width.min(height) as f32) / 2.0;
    for y in 0..height {
        for x in 0..width {
            let dx = x as f32 - center_x;
            let dy = y as f32 - center_y;
            if dy.mul_add(dy, dx * dx) > radius * radius {
                masked[(y * width + x) * 4 + 3] = 0;
            }
        }
    }
    masked
}

/// Handle for a decoded avatar, reused across frames while it stays cached.
pub fn handle(image: &Arc<RasterImage>) -> image::Handle {
    CACHE.with(|cache| cache.borrow_mut().handle(image))
}

/// One-shot viewer and clipboard images live only as long as their handle.
pub(crate) fn uncached(image: &RasterImage) -> image::Handle {
    image::Handle::from_rgba(
        image.width,
        image.height,
        Bytes::from_owner(Arc::clone(&image.rgba)),
    )
}

/// Weak keeps the allocation address unique without owning the pixel buffer.
pub fn handle_plain(image: &Arc<RasterImage>) -> image::Handle {
    PLAIN.with_borrow_mut(|ids| {
        let key = Arc::as_ptr(image) as usize;
        if let Some(&(_, id)) = ids.get(&key) {
            return image::Handle::Rgba {
                id,
                width: image.width,
                height: image.height,
                pixels: Bytes::from_owner(Arc::clone(&image.rgba)),
            };
        }
        if ids.len() >= CACHE_CAP {
            ids.retain(|_, (weak, _)| weak.strong_count() > 0);
        }
        let handle = uncached(image);
        if ids.len() < CACHE_CAP {
            ids.insert(key, (Arc::downgrade(image), handle.id()));
        }
        handle
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(seed: u8) -> Arc<RasterImage> {
        Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from([seed, 0, 0, 255]),
        })
    }

    #[test]
    fn plain_handle_shares_pixels_and_cache_does_not_pin_them() {
        let source = raster(42);
        let weak = Arc::downgrade(&source.rgba);
        let first = handle_plain(&source);
        assert_eq!(first.id(), handle_plain(&source).id());
        assert_ne!(first.id(), handle_plain(&raster(43)).id());
        let image::Handle::Rgba { pixels, .. } = first else {
            unreachable!()
        };
        assert!(
            std::ptr::eq(pixels.as_ptr(), source.rgba.as_ptr()),
            "copied decoded pixels"
        );
        drop(source);
        assert_eq!(pixels[0], 42);
        drop(pixels);
        assert!(weak.upgrade().is_none(), "cache kept a discarded preview");
    }

    #[test]
    fn the_same_avatar_reuses_one_handle() {
        let image = raster(1);
        let first = handle(&image);
        let second = handle(&image);
        assert_eq!(first, second);
    }

    #[test]
    fn circular_mask_clears_only_the_corners() {
        let mut rgba = vec![0u8; 8 * 8 * 4];
        for index in (3..rgba.len()).step_by(4) {
            rgba[index] = 255;
        }
        let masked = super::circular_mask(&rgba, 8, 8);
        let alpha = |x: usize, y: usize| masked[(y * 8 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "corner cleared");
        assert_eq!(alpha(7, 0), 0, "corner cleared");
        assert_eq!(alpha(0, 7), 0, "corner cleared");
        assert_eq!(alpha(7, 7), 0, "corner cleared");
        assert_eq!(alpha(4, 4), 255, "center kept");
        assert_eq!(alpha(4, 0), 255, "edge midpoint kept");
        assert_eq!(masked.len(), rgba.len());
    }

    #[test]
    fn mask_leaves_mismatched_buffers_untouched() {
        let rgba = vec![1u8; 10];
        assert_eq!(super::circular_mask(&rgba, 8, 8), rgba);
    }

    #[test]
    fn different_avatars_get_different_handles() {
        let a = handle(&raster(1));
        let b = handle(&raster(2));
        assert_ne!(a, b);
    }
}
