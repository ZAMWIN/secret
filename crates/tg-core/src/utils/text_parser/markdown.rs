//! Render parsed text parts as the `CommonMark` subset Slint can parse at
//! runtime through `slint::StyledText::from_markdown`.

use super::{PartKind, TextPart};

/// Escape characters that the Markdown/HTML parser would otherwise interpret.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, '\\' | '*' | '_' | '~' | '`' | '[' | ']' | '<' | '>') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Keep a link destination from terminating the Markdown link early.
fn escape_url(url: &str) -> String {
    url.replace('%', "%25")
        .replace('(', "%28")
        .replace(')', "%29")
        .replace(' ', "%20")
        .replace('"', "%22")
        .replace('<', "%3C")
        .replace('>', "%3E")
}

/// Convert styled parts into one Markdown string.
#[must_use]
pub fn to_markdown(parts: &[TextPart]) -> String {
    let mut out = String::new();
    for part in parts {
        if part.text.is_empty() {
            continue;
        }
        let text = escape(&part.text);
        match part.kind {
            PartKind::Plain => out.push_str(&text),
            PartKind::Bold => {
                out.push_str("**");
                out.push_str(&text);
                out.push_str("**");
            }
            PartKind::Italic => {
                out.push('_');
                out.push_str(&text);
                out.push('_');
            }
            PartKind::Code | PartKind::Pre => {
                out.push('`');
                out.push_str(&text);
                out.push('`');
            }
            PartKind::Link => {
                out.push('[');
                out.push_str(&text);
                out.push_str("](");
                out.push_str(&escape_url(part.url.as_deref().unwrap_or(&part.text)));
                out.push(')');
            }
            PartKind::Underline => {
                out.push_str("<u>");
                out.push_str(&text);
                out.push_str("</u>");
            }
            PartKind::Strike => {
                out.push_str("~~");
                out.push_str(&text);
                out.push_str("~~");
            }
            PartKind::Spoiler => {
                out.push_str("<font color=\"#7f7f7f\">");
                out.push_str(&text);
                out.push_str("</font>");
            }
        }
    }
    out
}
