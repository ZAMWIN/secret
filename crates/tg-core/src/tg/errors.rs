//! Error classification shared by the protocol and application layers.

use grammers_client::InvocationError;

/// Whether an error is Telegram's "show nothing to the user" code 406.
///
/// The server uses 406 for requests whose failure should be silent, so the UI
/// must not turn it into a toast, banner or login error. The request itself
/// still fails: callers keep their failure state.
pub fn is_ignored(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<InvocationError>()
            .is_some_and(is_ignored_invocation)
    })
}

/// Replace absolute filesystem paths in error text with `<path>`.
///
/// Error chains from the OS (and from TDLib file operations) regularly
/// embed the user's cache/session locations; those strings reach toasts,
/// the status banner and login errors, so they must not leak usernames
/// or directory layouts. Ordinary prose, URLs and relative fragments
/// pass through untouched.
pub fn sanitize_error_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        match path_span(&chars, index) {
            Some(end) => {
                out.push_str("<path>");
                index = end;
            }
            None => {
                out.push(chars[index]);
                index += 1;
            }
        }
    }
    out
}

/// If an absolute path starts at `start`, return the index just past it.
fn path_span(chars: &[char], start: usize) -> Option<usize> {
    // Windows drive path: `C:\...` or `C:/...` at a token boundary, so
    // the `s:/` inside `https://` does not count.
    if start + 2 < chars.len()
        && chars[start].is_ascii_alphabetic()
        && (start == 0 || !chars[start - 1].is_ascii_alphanumeric())
        && chars[start + 1] == ':'
        && (chars[start + 2] == '\\' || chars[start + 2] == '/')
    {
        return Some(consume_path(chars, start + 3));
    }
    // UNC path: `\\server\share\...`.
    if start + 1 < chars.len() && chars[start] == '\\' && chars[start + 1] == '\\' {
        return Some(consume_path(chars, start + 2));
    }
    // Unix absolute path at a token boundary, with a second separator so
    // plain words like "and/or" survive.
    if chars[start] == '/'
        && chars.get(start + 1).is_some_and(|next| *next != '/')
        && (start == 0 || matches!(chars[start - 1], ' ' | ':' | '(' | '"' | '\''))
    {
        let end = consume_path(chars, start + 1);
        if chars[start + 1..end].contains(&'/') {
            return Some(end);
        }
    }
    None
}

/// Consume path characters starting at `start`. Spaces belong to the path
/// only when the following segment continues it (`John Smith\file`), so
/// the sentence after an unpunctuated path is not eaten.
fn consume_path(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_ascii_alphanumeric() || matches!(ch, '\\' | '/' | '.' | '_' | '-' | '+') {
            index += 1;
            continue;
        }
        if ch == ' ' {
            let mut probe = index + 1;
            while probe < chars.len()
                && (chars[probe].is_ascii_alphanumeric() || matches!(chars[probe], '.' | '_' | '-'))
            {
                probe += 1;
            }
            if probe > index + 1
                && probe < chars.len()
                && (chars[probe] == '\\' || chars[probe] == '/')
            {
                index = probe;
                continue;
            }
        }
        break;
    }
    index
}

fn is_ignored_invocation(error: &InvocationError) -> bool {
    matches!(error, InvocationError::Rpc(rpc) if rpc.code == 406)
}

#[cfg(test)]
mod tests {
    use grammers_client::sender::RpcError;
    use grammers_client::InvocationError;

    use super::{is_ignored, sanitize_error_text};

    fn rpc(code: i32) -> InvocationError {
        InvocationError::Rpc(RpcError {
            code,
            name: "TEST_ERROR".into(),
            value: None,
            caused_by: None,
        })
    }

    #[test]
    fn absolute_paths_are_redacted_from_error_text() {
        let win = sanitize_error_text(r#"failed to read C:\Users\zam\secret\session.bin: denied"#);
        assert!(win.contains("<path>"), "{win}");
        assert!(!win.contains("zam"), "{win}");
        assert!(win.contains("denied"), "{win}");

        let spaced = sanitize_error_text(r#"open C:\Users\John Smith\file.txt: denied"#);
        assert!(!spaced.contains("Smith"), "{spaced}");

        let unc = sanitize_error_text(r"\\server\share\file.txt: denied");
        assert!(!unc.contains("server"), "{unc}");

        let unix = sanitize_error_text("open /home/zam/.tg/session.db: denied");
        assert!(!unix.contains("zam"), "{unix}");
        assert!(unix.contains("<path>"), "{unix}");
    }

    #[test]
    fn ordinary_error_text_is_untouched() {
        for text in [
            "connection reset by peer (os error 10054)",
            "and/or neither happened",
            "see https://example.com/docs for details",
            "TDLib error 400: Invalid user identifier",
        ] {
            assert_eq!(sanitize_error_text(text), text, "{text}");
        }
    }

    #[test]
    fn only_the_406_code_is_ignored() {
        assert!(is_ignored(&anyhow::Error::new(rpc(406))));
        assert!(is_ignored(
            &anyhow::Error::new(rpc(406)).context("send failed")
        ));
        assert!(!is_ignored(&anyhow::Error::new(rpc(420))));
        assert!(!is_ignored(&anyhow::anyhow!("plain failure")));
    }
}
