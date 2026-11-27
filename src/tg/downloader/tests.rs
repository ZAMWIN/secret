//! Tests for media identification and disk-cache paths.

use std::path::Path;

use grammers_client::media::Media;
use grammers_client::tl;

use super::{cache_path, cached_media_path, media_ref, MediaKind};

fn photo(id: i64) -> Media {
    Media::from_raw(tl::enums::MessageMedia::Photo(
        tl::types::MessageMediaPhoto {
            spoiler: false,
            photo: Some(tl::enums::Photo::Photo(tl::types::Photo {
                has_stickers: false,
                id,
                access_hash: 1,
                file_reference: Vec::new(),
                date: 0,
                sizes: Vec::new(),
                video_sizes: None,
                dc_id: 1,
            })),
            ttl_seconds: None,
            live_photo: false,
            video: None,
        },
    ))
    .expect("photo media")
}

fn sticker(id: i64) -> Media {
    Media::from_raw(tl::enums::MessageMedia::Document(
        tl::types::MessageMediaDocument {
            nopremium: false,
            spoiler: false,
            video: false,
            round: false,
            voice: false,
            document: Some(tl::enums::Document::Document(tl::types::Document {
                id,
                access_hash: 1,
                file_reference: Vec::new(),
                date: 0,
                mime_type: "image/webp".into(),
                size: 10,
                thumbs: None,
                video_thumbs: None,
                dc_id: 1,
                attributes: vec![tl::enums::DocumentAttribute::Sticker(
                    tl::types::DocumentAttributeSticker {
                        mask: false,
                        alt: "🙂".into(),
                        stickerset: tl::enums::InputStickerSet::Empty,
                        mask_coords: None,
                    },
                )],
            })),
            alt_documents: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        },
    ))
    .expect("sticker media")
}

#[test]
fn photo_id_and_jpg_cache_path() {
    let reference = media_ref(&photo(42)).expect("photo reference");
    assert_eq!(reference.file_id, 42);
    assert_eq!(reference.kind, MediaKind::Photo);
    assert_eq!(
        cache_path(Path::new("cache"), 42, MediaKind::Photo),
        Path::new("cache/42.jpg")
    );
}

#[test]
fn sticker_id_and_webp_cache_path() {
    let reference = media_ref(&sticker(99)).expect("sticker reference");
    assert_eq!(reference.file_id, 99);
    assert_eq!(reference.kind, MediaKind::Sticker);
    assert_eq!(
        cache_path(Path::new("cache"), 99, MediaKind::Sticker),
        Path::new("cache/99.webp")
    );
}

#[test]
fn cache_hit_needs_an_existing_file() {
    let dir = std::env::temp_dir().join(format!("tg-rs-media-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = cache_path(&dir, 7, MediaKind::Photo);
    std::fs::write(&path, b"cached").expect("write cached file");

    assert_eq!(cached_media_path(&dir, 7, MediaKind::Photo), Some(path));
    assert_eq!(cached_media_path(&dir, 8, MediaKind::Photo), None);

    std::fs::remove_dir_all(&dir).ok();
}
