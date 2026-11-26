//! Phone login flow: request code, sign in, optional 2FA (SRP).
//!
//! The session file is the hand-off point for a later `Client::stream_updates`
//! consumer; this module never starts the updates stream.

use std::path::{Path, PathBuf};

/// Resolve the session file path.
///
/// A non-empty `env_path` (e.g. `TG_SESSION_PATH`) wins; otherwise the file
/// lives at `<data_dir>/tg-rs/session.sqlite`, per the project convention.
pub fn resolve_session_path(env_path: Option<&str>, data_dir: &Path) -> PathBuf {
    match env_path {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => data_dir.join("tg-rs").join("session.sqlite"),
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_session_path;
    use std::path::Path;

    #[test]
    fn default_path_uses_data_dir() {
        let path = resolve_session_path(None, Path::new("/data"));
        assert_eq!(path, Path::new("/data/tg-rs/session.sqlite"));
    }
}
