//! Lightweight inline entity rendering for bubbles.
//!
//! Telegram sends styled ranges as UTF-16 offsets. The worker stores plain
//! text; this module converts the supported markers into spans that the Iced
//! shell renders. Spoiler and blockquote are intentionally reduced to plain
//! spans (see `DECISIONS.md`).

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

/// Parse the small inline-markup subset used by fixtures and user drafts.
///
/// Supported: `**bold**`, `_italic_`, `~~strike~~`, `` `code` ``,
/// `[label](url)`, and `@mention`. Unknown markers remain plain text.
pub fn parse(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;

    while index < chars.len() {
        let rest: String = chars[index..].iter().collect();
        if let Some(marker) = ["**", "~~", "`", "[", "@", "_"]
            .iter()
            .find(|marker| rest.starts_with(**marker))
        {
            if !plain.is_empty() {
                spans.push(Span {
                    text: std::mem::take(&mut plain),
                    kind: SpanKind::Plain,
                });
            }
            let marker = *marker;
            if marker == "@" {
                let end = chars[index + 1..]
                    .iter()
                    .position(|ch| ch.is_whitespace() || *ch == ' ')
                    .map(|offset| index + 1 + offset)
                    .unwrap_or(chars.len());
                spans.push(Span {
                    text: chars[index..end].iter().collect(),
                    kind: SpanKind::Mention,
                });
                index = end;
                continue;
            }
            if let Some(consumed) = parse_pair(&chars[index..], marker) {
                spans.push(consumed);
                index += consumed_len(&chars[index..], marker);
                continue;
            }
            plain.push(chars[index]);
            index += 1;
            continue;
        }
        plain.push(chars[index]);
        index += 1;
    }
    if !plain.is_empty() {
        spans.push(Span {
            text: plain,
            kind: SpanKind::Plain,
        });
    }
    if spans.is_empty() {
        spans.push(Span {
            text: String::new(),
            kind: SpanKind::Plain,
        });
    }
    spans
}

fn parse_pair(chars: &[char], marker: &str) -> Option<Span> {
    let open: Vec<char> = marker.chars().collect();
    let close: &[char] = if marker == "[" { &[] } else { &open };
    let start = open.len();
    let end = if marker == "[" {
        chars.iter().position(|ch| *ch == ']')?
    } else {
        chars[start..].iter().position(|ch| *ch == close[0])? + start
    };
    let body: String = chars[start..end].iter().collect();
    let kind = match marker {
        "**" => SpanKind::Bold,
        "~~" => SpanKind::Strike,
        "`" => SpanKind::Code,
        "[" => {
            let after = end + 1;
            if chars.get(after) != Some(&'(') {
                return None;
            }
            let url_end = chars[after + 1..].iter().position(|ch| *ch == ')')? + after + 1;
            SpanKind::Link(chars[after + 1..url_end].iter().collect())
        }
        "_" => SpanKind::Italic,
        _ => SpanKind::Plain,
    };
    Some(Span { text: body, kind })
}

fn consumed_len(chars: &[char], marker: &str) -> usize {
    if marker == "[" {
        chars
            .iter()
            .position(|ch| *ch == ')')
            .map(|i| i + 1)
            .unwrap_or(chars.len())
    } else {
        let open: Vec<char> = marker.chars().collect();
        let rest = &chars[open.len()..];
        rest.iter()
            .position(|ch| *ch == open[0])
            .map(|i| i + open.len() * 2)
            .unwrap_or(chars.len())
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
}
