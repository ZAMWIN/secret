//! Lightweight inline entity rendering for bubbles.
//!
//! Telegram sends styled ranges as UTF-16 offsets. `tg-core` projects them to a
//! small Markdown subset (`**bold**`, `_italic_`, `~~strike~~`, `` `code` ``,
//! `[label](url)`, `<u>underline</u>` and `<font …>spoiler</font>`) and escapes
//! every Markdown-special character with a backslash. This module parses that
//! exact subset in one linear pass: escapes are honoured, and the tag-based
//! underline/spoiler forms never leak as literal text.
//!
//! Spoiler and blockquote are intentionally reduced to plain spans (see
//! `DECISIONS.md`).

/// Visual style of one text run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanKind {
    Plain,
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Pre,
    Link(String),
    Mention,
}

/// One contiguous run of styled text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub kind: SpanKind,
}

/// Parse the inline-markup subset produced by `tg-core` and used by fixtures.
///
/// Supported: `**bold**`, `_italic_`, `~~strike~~`, `` `code` ``,
/// `[label](url)`, `@mention`, `<u>underline</u>` and `<font …>text</font>`.
/// A backslash makes the next character literal. Unknown markers stay plain.
pub fn parse(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans = Vec::new();
    let mut plain = String::new();
    let mut index = 0;

    while index < chars.len() {
        if chars[index] == '\\' {
            match chars.get(index + 1) {
                Some(&escaped) => {
                    plain.push(escaped);
                    index += 2;
                }
                None => {
                    plain.push('\\');
                    index += 1;
                }
            }
            continue;
        }
        if let Some((span, next)) = marker(&chars, index) {
            flush(&mut spans, &mut plain);
            spans.push(span);
            index = next;
            continue;
        }
        plain.push(chars[index]);
        index += 1;
    }

    flush(&mut spans, &mut plain);
    if spans.is_empty() {
        spans.push(Span {
            text: String::new(),
            kind: SpanKind::Plain,
        });
    }
    spans
}

/// Recognise one marker at `index`, returning its span and the next index.
fn marker(chars: &[char], index: usize) -> Option<(Span, usize)> {
    let rest = &chars[index..];
    if rest.starts_with(&['*', '*']) {
        return pair(chars, index, &['*', '*'], SpanKind::Bold);
    }
    if rest.starts_with(&['~', '~']) {
        return pair(chars, index, &['~', '~'], SpanKind::Strike);
    }
    if rest.starts_with(&['<', 'u', '>']) {
        return wrapped(
            chars,
            index,
            &['<', 'u', '>'],
            &['<', '/', 'u', '>'],
            SpanKind::Underline,
        );
    }
    if rest.starts_with(&['<', 'f', 'o', 'n', 't']) {
        let tag_end = find(chars, index + 5, &['>'])?;
        return wrapped(
            chars,
            tag_end + 1,
            &[],
            &['<', '/', 'f', 'o', 'n', 't', '>'],
            SpanKind::Plain,
        );
    }
    match rest.first()? {
        '`' => pair_unescaped(chars, index, '`', SpanKind::Code),
        '_' => pair_unescaped(chars, index, '_', SpanKind::Italic),
        '[' => link(chars, index),
        '@' => mention(chars, index),
        _ => None,
    }
}

fn pair(chars: &[char], index: usize, needle: &[char], kind: SpanKind) -> Option<(Span, usize)> {
    let start = index + needle.len();
    let end = find(chars, start, needle)?;
    Some((
        Span {
            text: unescape(&chars[start..end]),
            kind,
        },
        end + needle.len(),
    ))
}

fn pair_unescaped(
    chars: &[char],
    index: usize,
    target: char,
    kind: SpanKind,
) -> Option<(Span, usize)> {
    let start = index + 1;
    let end = find_unescaped(chars, start, target)?;
    Some((
        Span {
            text: unescape(&chars[start..end]),
            kind,
        },
        end + 1,
    ))
}

fn wrapped(
    chars: &[char],
    index: usize,
    open: &[char],
    close: &[char],
    kind: SpanKind,
) -> Option<(Span, usize)> {
    let start = index + open.len();
    let end = find(chars, start, close)?;
    Some((
        Span {
            text: unescape(&chars[start..end]),
            kind,
        },
        end + close.len(),
    ))
}

fn link(chars: &[char], index: usize) -> Option<(Span, usize)> {
    let label_end = find_unescaped(chars, index + 1, ']')?;
    if chars.get(label_end + 1) != Some(&'(') {
        return None;
    }
    let url_end = find(chars, label_end + 2, &[')'])?;
    Some((
        Span {
            text: unescape(&chars[index + 1..label_end]),
            kind: SpanKind::Link(unescape(&chars[label_end + 2..url_end])),
        },
        url_end + 1,
    ))
}

fn mention(chars: &[char], index: usize) -> Option<(Span, usize)> {
    let end = chars[index + 1..]
        .iter()
        .position(|ch| ch.is_whitespace())
        .map(|offset| index + 1 + offset)
        .unwrap_or(chars.len());
    Some((
        Span {
            text: chars[index..end].iter().collect(),
            kind: SpanKind::Mention,
        },
        end,
    ))
}

/// First occurrence of `needle` at or after `from`.
fn find(chars: &[char], from: usize, needle: &[char]) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    (from..=chars.len().checked_sub(needle.len())?)
        .find(|&start| &chars[start..start + needle.len()] == needle)
}

/// First unescaped `target` at or after `from`.
fn find_unescaped(chars: &[char], from: usize, target: char) -> Option<usize> {
    let mut index = from;
    while index < chars.len() {
        match chars[index] {
            '\\' => index += 2,
            ch if ch == target => return Some(index),
            _ => index += 1,
        }
    }
    None
}

/// Drop the backslash before each escaped character.
fn unescape(chars: &[char]) -> String {
    let mut out = String::with_capacity(chars.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\\' && index + 1 < chars.len() {
            out.push(chars[index + 1]);
            index += 2;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

fn flush(spans: &mut Vec<Span>, plain: &mut String) {
    if !plain.is_empty() {
        spans.push(Span {
            text: std::mem::take(plain),
            kind: SpanKind::Plain,
        });
    }
}

/// Plain-text projection used for sidebar previews and copy-to-clipboard.
pub fn plain_text(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_markers() {
        let spans = parse("hi **bold** and `code` @ada");
        assert!(spans
            .iter()
            .any(|s| s.kind == SpanKind::Bold && s.text == "bold"));
        assert!(spans.iter().any(|s| s.kind == SpanKind::Code));
        assert!(spans.iter().any(|s| s.kind == SpanKind::Mention));
        assert_eq!(plain_text(&spans), "hi bold and code @ada");
    }

    #[test]
    fn link_and_strike() {
        let spans = parse("~~old~~ [label](https://example.com)");
        assert!(spans.iter().any(|s| s.kind == SpanKind::Strike));
        assert!(spans
            .iter()
            .any(|s| matches!(s.kind, SpanKind::Link(ref url) if url == "https://example.com")));
    }

    #[test]
    fn empty_input_has_one_span() {
        assert_eq!(
            parse(""),
            vec![Span {
                text: String::new(),
                kind: SpanKind::Plain
            }]
        );
    }

    #[test]
    fn underline_and_spoiler_tags_never_leak_as_text() {
        let spans = parse("<u>under</u> <font color=\"#7f7f7f\">hidden</font>");

        assert!(spans
            .iter()
            .any(|span| span.kind == SpanKind::Underline && span.text == "under"));
        assert!(spans
            .iter()
            .any(|span| span.kind == SpanKind::Plain && span.text == "hidden"));
        assert!(!plain_text(&spans).contains('<'));
    }

    #[test]
    fn escaped_markers_stay_literal() {
        let spans = parse(r"\*not bold\* and \_not italic\_");

        assert_eq!(plain_text(&spans), "*not bold* and _not italic_");
        assert!(spans.iter().all(|span| span.kind == SpanKind::Plain));
    }

    #[test]
    fn an_escaped_closing_marker_does_not_end_a_span() {
        let spans = parse("**a\\`b**");

        assert_eq!(spans[0].kind, SpanKind::Bold);
        assert_eq!(spans[0].text, "a`b");
    }

    #[test]
    fn an_escaped_bracket_stays_inside_a_link_label() {
        let spans = parse("[a\\]b](https://example.com)");

        assert_eq!(spans[0].text, "a]b");
        assert!(matches!(spans[0].kind, SpanKind::Link(ref url) if url == "https://example.com"));
    }

    #[test]
    fn an_escaped_backslash_is_one_literal_backslash() {
        assert_eq!(plain_text(&parse(r"a\\b")), r"a\b");
    }
}
