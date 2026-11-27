//! Offline fixtures for Windows desktop sticker and emoji presentation.

use super::*;

#[test]
fn still_webp_decodes_with_its_original_pixels() {
    // Lossless 2×2 RGBA WebP made from four identical opaque pixels.
    let sticker = [
        82, 73, 70, 70, 30, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 17, 0, 0, 0, 47, 1, 64, 0, 0,
        7, 80, 134, 154, 23, 170, 255, 129, 136, 232, 127, 0, 0,
    ];
    let decoded =
        crate::tg::pixels::decode(sticker.to_vec(), 128).expect("decode lossless fixture");
    let image = to_image(Some(&decoded));
    let pixels = image.to_rgba8().expect("sticker pixels");
    assert_eq!((pixels.width(), pixels.height()), (2, 2));
    assert_eq!(&pixels.as_bytes()[..4], [230, 12, 80, 255]);
}

#[test]
fn rich_text_keeps_joiners_and_presentation_selectors_for_the_renderer() {
    let unicode = "hi ❤️ 👩🏽‍💻 🇬🇧";
    let mut message = crate::tg::client::optimistic_message(unicode, 1);
    message.rich_text = format!("**{unicode}**");
    let styled = styled_text(&message);
    assert_eq!(
        styled,
        slint::StyledText::from_markdown(&format!("**{unicode}**")).expect("fixture Markdown")
    );
}
