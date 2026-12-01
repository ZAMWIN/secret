//! Cached Iced image handles for decoded avatars.
//!
//! `Handle::from_rgba` allocates a fresh image id, so building one per row on
//! every frame forces the renderer to upload the same pixels again. The cache
//! keys on the shared `Arc` allocation and keeps a strong reference, so an id
//! can never be reused by a different image.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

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
        let handle =
            image::Handle::from_rgba(image.width, image.height, image.rgba.as_ref().to_vec());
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
}

/// Handle for a decoded avatar, reused across frames while it stays cached.
pub fn handle(image: &Arc<RasterImage>) -> image::Handle {
    CACHE.with(|cache| cache.borrow_mut().handle(image))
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
    fn the_same_avatar_reuses_one_handle() {
        let image = raster(1);
        let first = handle(&image);
        let second = handle(&image);
        assert_eq!(first, second);
    }

    #[test]
    fn different_avatars_get_different_handles() {
        let a = handle(&raster(1));
        let b = handle(&raster(2));
        assert_ne!(a, b);
    }
}
