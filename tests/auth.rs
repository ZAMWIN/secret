//! Offline tests for the login helpers. Real `login` is verified manually via
//! `cargo run -- --login`; no network calls are made here.

// The crate is binary-only, so include the module under test instead of
// importing a library crate that does not exist. The login helpers are used
// through the binary, not this test crate, so they are dead code here only.
#[allow(dead_code)]
#[path = "../src/tg/auth.rs"]
mod auth;

use std::path::{Path, PathBuf};

use auth::{prepare_session_file, resolve_session_path, verify_session_file};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tg-rs-auth-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn explicit_env_path_wins() {
    let path = resolve_session_path(Some("/custom/session.db"), Path::new("/data"));
    assert_eq!(path, PathBuf::from("/custom/session.db"));
}

#[test]
fn empty_env_path_falls_back_to_data_dir() {
    let path = resolve_session_path(Some(""), Path::new("/data"));
    assert_eq!(path, PathBuf::from("/data/tg-rs/session.sqlite"));
}

#[test]
fn absent_env_path_falls_back_to_data_dir() {
    let path = resolve_session_path(None, Path::new("/data"));
    assert_eq!(path, PathBuf::from("/data/tg-rs/session.sqlite"));
}

#[test]
fn different_data_dirs_give_different_paths() {
    let first = resolve_session_path(None, Path::new("/first"));
    let second = resolve_session_path(None, Path::new("/second"));
    assert_ne!(first, second);
}

#[test]
fn session_parent_directory_is_created() {
    let base = temp_dir("parent");
    let path = base.join("nested").join("deeper").join("session.sqlite");
    prepare_session_file(&path).expect("prepare session file");
    assert!(path.parent().expect("parent").is_dir());
}

#[cfg(unix)]
#[test]
fn session_file_is_created_with_0600() {
    use std::os::unix::fs::PermissionsExt;

    let base = temp_dir("mode");
    let path = base.join("tg-rs").join("session.sqlite");
    prepare_session_file(&path).expect("prepare session file");

    assert!(path.is_file());
    let mode = std::fs::metadata(&path)
        .expect("stat session file")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

#[cfg(windows)]
#[test]
fn session_file_exists_and_is_non_empty() {
    let base = temp_dir("windows");
    let path = base.join("tg-rs").join("session.sqlite");
    prepare_session_file(&path).expect("prepare session file");
    // SQLite writes the file on open; simulate that step without network.
    std::fs::write(&path, b"session").expect("write session bytes");

    assert!(path.is_file());
    verify_session_file(&path).expect("verify session file");
}
