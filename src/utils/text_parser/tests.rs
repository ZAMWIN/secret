//! Characterization tests for the tdesktop entity-to-markup port.

use grammers_client::tl::{self, enums, types};

use crate::utils::text_parser::{format_markdown, parse_entities, PartKind};

fn bold(offset: i32, length: i32) -> enums::MessageEntity {
    types::MessageEntityBold { offset, length }.into()
}

fn text_url(offset: i32, length: i32, url: &str) -> enums::MessageEntity {
    types::MessageEntityTextUrl {
        offset,
        length,
        url: url.into(),
    }
    .into()
}

#[test]
fn bold_and_text_url_become_slint_markdown() {
    let text = "hello bold world";
    let entities = [bold(6, 4), text_url(11, 5, "https://example.com")];
    assert_eq!(
        format_markdown(text, &entities),
        "hello **bold** [world](https://example.com)"
    );
}

#[test]
fn entity_offsets_are_utf16_code_units() {
    let text = "👋 Привет";
    assert_eq!(format_markdown(text, &[bold(3, 6)]), "👋 **Привет**");
}

#[test]
fn code_and_spoiler_get_distinct_markup() {
    let text = "x code spoil";
    let entities = [
        tl::types::MessageEntityCode {
            offset: 2,
            length: 4,
        }
        .into(),
        tl::types::MessageEntitySpoiler {
            offset: 7,
            length: 5,
        }
        .into(),
    ];
    assert_eq!(
        format_markdown(text, &entities),
        "x `code` <font color=\"#7f7f7f\">spoil</font>"
    );
}

#[test]
fn parse_entities_keeps_plain_gaps_and_input_order() {
    let parts = parse_entities("hello bold world", &[bold(6, 4)]);
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].text, "hello ");
    assert_eq!(parts[0].kind, PartKind::Plain);
    assert_eq!(parts[1].text, "bold");
    assert_eq!(parts[1].kind, PartKind::Bold);
    assert_eq!(parts[2].text, " world");
}

#[test]
fn invalid_entities_are_skipped() {
    let entities = [
        bold(-1, 2),
        bold(0, 0),
        bold(0, 100),
        bold(6, 4),
        bold(7, 2),
    ];
    let parts = parse_entities("hello bold world", &entities);
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[1].text, "bold");
    assert_eq!(parts[1].kind, PartKind::Bold);
}

#[test]
fn markdown_specials_in_plain_text_are_escaped() {
    assert_eq!(
        format_markdown("a*b_c~d`[e]", &[]),
        "a\\*b\\_c\\~d\\`\\[e\\]"
    );
}

#[test]
fn automatic_url_links_its_own_text() {
    let entity: enums::MessageEntity = tl::types::MessageEntityUrl {
        offset: 0,
        length: 19,
    }
    .into();
    let text = "https://example.com";
    let parts = parse_entities(text, std::slice::from_ref(&entity));
    assert_eq!(parts[0].kind, PartKind::Link);
    assert_eq!(parts[0].url.as_deref(), None);
    assert_eq!(
        format_markdown(text, &[entity]),
        "[https://example.com](https://example.com)"
    );
}

#[test]
fn link_target_is_escaped_for_markdown() {
    let url = "https://example.com/a(b c)";
    assert_eq!(
        format_markdown("link", &[text_url(0, 4, url)]),
        "[link](https://example.com/a%28b%20c%29)"
    );
}

#[test]
fn unsupported_entity_kinds_stay_plain() {
    let entity: enums::MessageEntity = tl::types::MessageEntityCustomEmoji {
        offset: 0,
        length: 2,
        document_id: 1,
    }
    .into();
    assert_eq!(parse_entities("ok", &[entity])[0].kind, PartKind::Plain);
}
