//! Convert `TDLib` formatting entities into the app's inline-markup subset.
//!
//! `TDLib` reports styled ranges as UTF-16 offsets over the message text. The UI
//! parses a small Markdown-like subset (`**bold**`, `_italic_`, `~~strike~~`,
//! `` `code` ``, `[label](url)`, `<u>underline</u>`), so this module projects
//! the supported entity kinds onto it and escapes every marker character.
//! Entities that overlap instead of nesting are dropped: the parser must never
//! receive an unbalanced marker.

use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::TextEntity;

/// One styled range with the markers that open and close it.
struct Styled {
    start: usize,
    end: usize,
    open: String,
    close: String,
}

/// Markup for `text`, or `None` when nothing supported is styled.
#[must_use]
pub fn rich_text(text: &str, entities: &[TextEntity]) -> Option<String> {
    if entities.is_empty() {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut utf16_to_char = Vec::with_capacity(text.len() + 1);
    for (index, ch) in chars.iter().enumerate() {
        for _ in 0..ch.len_utf16() {
            utf16_to_char.push(index);
        }
    }
    utf16_to_char.push(chars.len());

    let mut styled: Vec<Styled> = entities
        .iter()
        .filter_map(|entity| {
            let start = usize::try_from(entity.offset).ok()?;
            let end = start.checked_add(usize::try_from(entity.length).ok()?)?;
            let start = *utf16_to_char.get(start)?;
            let end = *utf16_to_char.get(end)?;
            if start >= end {
                return None;
            }
            let (open, close) = markers(&entity.r#type, &chars[start..end])?;
            Some(Styled {
                start,
                end,
                open,
                close,
            })
        })
        .collect();
    styled.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));

    // Keep only properly nested ranges; the rest stay plain.
    let mut accepted: Vec<Styled> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for item in styled {
        while stack
            .last()
            .is_some_and(|&open| accepted[open].end <= item.start)
        {
            stack.pop();
        }
        if stack
            .last()
            .is_some_and(|&open| item.end > accepted[open].end)
        {
            continue;
        }
        stack.push(accepted.len());
        accepted.push(item);
    }
    if accepted.is_empty() {
        return None;
    }

    let mut out = String::new();
    for index in 0..=chars.len() {
        for item in accepted.iter().rev().filter(|item| item.end == index) {
            out.push_str(&item.close);
        }
        for item in accepted.iter().filter(|item| item.start == index) {
            out.push_str(&item.open);
        }
        if let Some(ch) = chars.get(index) {
            escape(*ch, &mut out);
        }
    }
    Some(out)
}

/// Markers for one entity kind; `None` for kinds the UI cannot draw.
fn markers(kind: &TextEntityType, text: &[char]) -> Option<(String, String)> {
    let pair = |open: &str, close: &str| Some((open.to_owned(), close.to_owned()));
    match kind {
        TextEntityType::Bold => pair("**", "**"),
        TextEntityType::Italic => pair("_", "_"),
        TextEntityType::Underline => pair("<u>", "</u>"),
        TextEntityType::Strikethrough => pair("~~", "~~"),
        TextEntityType::Code | TextEntityType::Pre | TextEntityType::PreCode(_) => pair("`", "`"),
        TextEntityType::TextUrl(url) => link(&url.url),
        TextEntityType::Url => {
            let url: String = text.iter().collect();
            link(&url)
        }
        _ => None,
    }
}

/// Link markers around a label; a URL with `)` would break the parser.
fn link(url: &str) -> Option<(String, String)> {
    if url.is_empty() || url.contains(')') {
        return None;
    }
    Some(("[".to_owned(), format!("]({url})")))
}

/// Append one character, escaping every marker the parser honours.
fn escape(ch: char, out: &mut String) {
    if matches!(
        ch,
        '\\' | '*' | '_' | '~' | '`' | '[' | ']' | '(' | ')' | '<' | '>' | '@'
    ) {
        out.push('\\');
    }
    out.push(ch);
}

#[cfg(test)]
mod tests {
    use super::rich_text;
    use crate::text::{parse, plain_text};
    use tdlib_rs::enums::TextEntityType;
    use tdlib_rs::types::{TextEntity, TextEntityTypeTextUrl};

    fn entity(offset: i32, length: i32, r#type: TextEntityType) -> TextEntity {
        TextEntity {
            offset,
            length,
            r#type,
        }
    }

    #[test]
    fn bold_ranges_become_balanced_markers() {
        let markup = rich_text("hello world", &[entity(0, 5, TextEntityType::Bold)])
            .expect("a styled range");

        assert_eq!(markup, "**hello** world");
    }

    #[test]
    fn nested_ranges_close_inner_first() {
        let markup = rich_text(
            "abc",
            &[
                entity(0, 3, TextEntityType::Bold),
                entity(1, 1, TextEntityType::Italic),
            ],
        )
        .expect("nested ranges");

        assert_eq!(markup, "**a_b_c**");
    }

    #[test]
    fn overlapping_ranges_are_dropped_instead_of_unbalanced() {
        let markup = rich_text(
            "abcd",
            &[
                entity(0, 3, TextEntityType::Bold),
                entity(2, 2, TextEntityType::Italic),
            ],
        )
        .expect("the outer range survives");

        assert_eq!(markup, "**abc**d");
    }

    #[test]
    fn utf16_offsets_account_for_surrogate_pairs() {
        // "👍" is two UTF-16 units; the bold range covers "ok" after it.
        let markup =
            rich_text("👍ok", &[entity(2, 2, TextEntityType::Bold)]).expect("a styled range");

        assert_eq!(markup, "👍**ok**");
    }

    #[test]
    fn marker_characters_are_escaped() {
        let markup = rich_text("*not bold*", &[entity(0, 10, TextEntityType::Italic)])
            .expect("a styled range");

        assert_eq!(markup, "_\\*not bold\\*_");
    }

    #[test]
    fn links_carry_their_url_and_reject_breaking_ones() {
        let url = |url: &str| TextEntityType::TextUrl(TextEntityTypeTextUrl { url: url.into() });
        assert_eq!(
            rich_text("site", &[entity(0, 4, url("https://example.com"))]),
            Some("[site](https://example.com)".into())
        );
        assert_eq!(
            rich_text("site", &[entity(0, 4, url("https://example.com/a)b"))]),
            None
        );
    }

    #[test]
    fn unsupported_kinds_leave_the_text_plain() {
        assert_eq!(
            rich_text("hi #tag", &[entity(3, 4, TextEntityType::Hashtag)]),
            None
        );
    }

    #[test]
    fn output_parses_back_to_the_visible_text() {
        let markup = rich_text(
            "a * b",
            &[
                entity(0, 1, TextEntityType::Bold),
                entity(2, 3, TextEntityType::Strikethrough),
            ],
        )
        .expect("styled ranges");

        let spans = parse(&markup);
        assert_eq!(plain_text(&spans), "a * b");
    }
}
