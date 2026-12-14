//! Apply Telegram message entities to plain text.
//!
//! Ported from `Data::ParseText` in tdesktop's export data model: entities are
//! consumed in server order, invalid ranges are skipped, and the untouched
//! gaps between them stay plain. The resulting parts are rendered as the
//! `CommonMark` subset understood by Slint's `StyledText` element.

use grammers_client::tl::enums::MessageEntity;

mod markdown;
#[cfg(test)]
mod tests;

pub use markdown::to_markdown;

/// Visual style carried by one text span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// No entity applied.
    Plain,
    /// `messageEntityBold`.
    Bold,
    /// `messageEntityItalic`.
    Italic,
    /// `messageEntityCode`.
    Code,
    /// `messageEntityPre`.
    Pre,
    /// A link, with `url` set only for `messageEntityTextUrl`.
    Link,
    /// `messageEntityUnderline`.
    Underline,
    /// `messageEntityStrike`.
    Strike,
    /// `messageEntitySpoiler`.
    Spoiler,
}

/// One contiguous styled span of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPart {
    /// The exact slice of the original UTF-8 text covered by the entity.
    pub text: String,
    /// Formatting to apply to this slice.
    pub kind: PartKind,
    /// Link target for [`PartKind::Link`], or `None` to link the slice itself.
    pub url: Option<String>,
}

/// Translate a Telegram UTF-16 offset into a UTF-8 byte index.
fn byte_at(text: &str, units: i32) -> Option<usize> {
    if units < 0 {
        return None;
    }
    let mut seen = 0_i32;
    for (byte, ch) in text.char_indices() {
        if seen == units {
            return Some(byte);
        }
        seen = seen.checked_add(i32::try_from(ch.len_utf16()).ok()?)?;
        if seen > units {
            return None;
        }
    }
    (seen == units).then_some(text.len())
}

/// Style and optional data for one entity over its own text slice.
fn describe(entity: &MessageEntity, slice: &str) -> (PartKind, Option<String>) {
    match entity {
        MessageEntity::Bold(_) => (PartKind::Bold, None),
        MessageEntity::Italic(_) => (PartKind::Italic, None),
        MessageEntity::Code(_) => (PartKind::Code, None),
        MessageEntity::Pre(_) => (PartKind::Pre, None),
        MessageEntity::TextUrl(e) => (PartKind::Link, Some(e.url.clone())),
        MessageEntity::Url(_) => (PartKind::Link, None),
        MessageEntity::Mention(_) => (
            PartKind::Link,
            Some(format!("https://t.me/{}", slice.trim_start_matches('@'))),
        ),
        MessageEntity::Email(_) => (PartKind::Link, Some(format!("mailto:{slice}"))),
        MessageEntity::Phone(_) => (PartKind::Link, Some(format!("tel:{slice}"))),
        MessageEntity::Underline(_) => (PartKind::Underline, None),
        MessageEntity::Strike(_) => (PartKind::Strike, None),
        MessageEntity::Spoiler(_) => (PartKind::Spoiler, None),
        _ => (PartKind::Plain, None),
    }
}

/// Split `text` into styled parts, mirroring tdesktop's `ParseText`.
#[must_use]
pub fn parse_entities(text: &str, entities: &[MessageEntity]) -> Vec<TextPart> {
    let mut parts = Vec::with_capacity(entities.len() + 1);
    let mut offset = 0;
    for entity in entities {
        let Some(start) = byte_at(text, entity.offset()) else {
            continue;
        };
        let Some(end) = entity
            .offset()
            .checked_add(entity.length())
            .and_then(|last| byte_at(text, last))
        else {
            continue;
        };
        if entity.length() <= 0 || start < offset || end <= start {
            continue;
        }
        if start > offset {
            parts.push(TextPart {
                text: text[offset..start].to_owned(),
                kind: PartKind::Plain,
                url: None,
            });
        }
        let (kind, url) = describe(entity, &text[start..end]);
        parts.push(TextPart {
            text: text[start..end].to_owned(),
            kind,
            url,
        });
        offset = end;
    }
    if offset < text.len() {
        parts.push(TextPart {
            text: text[offset..].to_owned(),
            kind: PartKind::Plain,
            url: None,
        });
    }
    parts
}

/// Render text and entities directly as Slint `StyledText` markup.
#[must_use]
pub fn format_markdown(text: &str, entities: &[MessageEntity]) -> String {
    to_markdown(&parse_entities(text, entities))
}
