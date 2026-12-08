//! Tests for media identification and disk-cache paths.

use std::path::Path;

use grammers_client::media::Media;
use grammers_client::tl;

use super::{
    cache_path, cached_full_path, cached_media_path, full_path, largest_thumb, media_ref,
    preview_path, smallest_thumb, thumb_path, MediaKind,
};

fn photo_with_sizes(id: i64, sizes: Vec<tl::enums::PhotoSize>) -> Media {
    Media::from_raw(tl::enums::MessageMedia::Photo(
        tl::types::MessageMediaPhoto {
            spoiler: false,
            photo: Some(tl::enums::Photo::Photo(tl::types::Photo {
                has_stickers: false,
                id,
                access_hash: 1,
                file_reference: Vec::new(),
                date: 0,
                sizes,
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

fn photo(id: i64) -> Media {
    photo_with_sizes(id, Vec::new())
}

fn size(kind: &str, bytes: i32) -> tl::enums::PhotoSize {
    tl::enums::PhotoSize::Size(tl::types::PhotoSize {
        r#type: kind.into(),
        w: 100,
        h: 100,
        size: bytes,
    })
}

/// `photoPathSize` carries a vector outline, not a JPEG payload.
fn vector_path(bytes: usize) -> tl::enums::PhotoSize {
    tl::enums::PhotoSize::PhotoPathSize(tl::types::PhotoPathSize {
        r#type: "j".into(),
        bytes: vec![0x2a; bytes],
    })
}

#[test]
fn a_regular_photo_is_not_classified_as_unsupported() {
    let media = photo(1);
    assert!(super::unsupported(&media).is_none());
}

#[test]
fn a_photo_without_usable_sizes_has_no_media_reference() {
    // `Photo::id()` would unwrap a missing raw photo inside grammers.
    assert!(media_ref(&photo(1)).is_none());
}

#[test]
fn vector_path_thumbnails_are_never_chosen() {
    // "j" is the smallest entry, but its bytes are a vector outline rather
    // than a decodable image, so the raster size must win.
    let Media::Photo(photo) =
        photo_with_sizes(1, vec![vector_path(24), size("m", 400), size("y", 9_000)])
    else {
        panic!("expected photo");
    };
    let thumb = smallest_thumb(&photo).expect("thumbnail");
    assert_eq!(thumb.photo_type(), "m");
    assert_eq!(thumb.size(), 400);
}

#[test]
fn a_photo_with_only_a_vector_path_has_no_thumbnail() {
    let Media::Photo(photo) = photo_with_sizes(1, vec![vector_path(24)]) else {
        panic!("expected photo");
    };
    assert!(smallest_thumb(&photo).is_none());
}

#[test]
fn smallest_usable_thumbnail_is_chosen() {
    let Media::Photo(photo) = photo_with_sizes(1, vec![size("y", 9_000), size("m", 400)]) else {
        panic!("expected photo");
    };
    let thumb = smallest_thumb(&photo).expect("thumbnail");
    assert_eq!(thumb.size(), 400);
    assert_eq!(thumb.photo_type(), "m");
}

#[test]
fn thumbnail_cache_path_is_separate_from_the_full_file() {
    assert_eq!(
        thumb_path(Path::new("cache"), 42),
        Path::new("cache/42_thumb.jpg")
    );
    assert_eq!(
        full_path(Path::new("cache"), 42),
        Path::new("cache/42_full.jpg")
    );
}

#[test]
fn preview_cache_path_is_separate_from_downloaded_media() {
    assert_eq!(
        preview_path(Path::new("cache"), 42),
        Path::new("cache/42_preview.png")
    );
}

#[test]
fn photo_reference_keeps_thumbnail_dimensions_for_stable_layout() {
    let thumb = tl::types::PhotoSize {
        r#type: "m".into(),
        w: 640,
        h: 480,
        size: 400,
    };
    let reference = media_ref(&photo_with_sizes(
        42,
        vec![tl::enums::PhotoSize::Size(thumb)],
    ))
    .expect("photo media reference");

    assert_eq!(reference.dimensions, Some((640, 480)));
}

#[test]
fn largest_photo_size_is_chosen_for_the_lightbox() {
    let Media::Photo(photo) =
        photo_with_sizes(1, vec![size("y", 9_000), size("m", 400), size("w", 12_000)])
    else {
        panic!("expected photo");
    };
    let full = largest_thumb(&photo).expect("full size");
    assert_eq!(full.size(), 12_000);
    assert_eq!(full.photo_type(), "w");
}

#[test]
fn cached_full_photo_requires_an_existing_file() {
    let dir = std::env::temp_dir().join(format!("tg-rs-full-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    assert_eq!(cached_full_path(&dir, 7), None);
    let path = full_path(&dir, 7);
    std::fs::write(&path, b"full").expect("write full photo");
    assert_eq!(cached_full_path(&dir, 7), Some(path));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cached_photo_prefers_the_thumbnail() {
    let dir = std::env::temp_dir().join(format!("tg-rs-thumb-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let full = cache_path(&dir, 42, MediaKind::Photo);
    let thumb = thumb_path(&dir, 42);
    let sticker = cache_path(&dir, 43, MediaKind::Sticker);
    std::fs::write(&full, b"full").expect("write full");
    std::fs::write(&thumb, b"thumb").expect("write thumb");
    std::fs::write(&sticker, b"sticker").expect("write sticker");

    assert_eq!(cached_media_path(&dir, 42, MediaKind::Photo), Some(thumb));
    assert_eq!(
        cached_media_path(&dir, 43, MediaKind::Sticker),
        Some(cache_path(&dir, 43, MediaKind::Sticker))
    );

    std::fs::remove_dir_all(&dir).ok();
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
    let reference =
        media_ref(&photo_with_sizes(42, vec![size("m", 400)])).expect("photo reference");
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

#[tokio::test]
async fn only_three_downloads_run_at_once() {
    let mut held = Vec::new();
    for _ in 0..super::MAX_CONCURRENT_DOWNLOADS {
        held.push(super::DOWNLOAD_LIMIT.acquire().await.expect("media permit"));
    }
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    let waiter = tokio::spawn(async move {
        let _permit = super::DOWNLOAD_LIMIT.acquire().await.expect("media permit");
        let _ = tx.send(());
    });

    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut rx)
            .await
            .is_err(),
        "fourth download must wait"
    );
    drop(held.pop().expect("third permit"));
    tokio::time::timeout(std::time::Duration::from_secs(1), rx)
        .await
        .expect("permit released")
        .expect("signal sent");
    waiter.await.expect("waiter task");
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
