//! Phone login flow: request code, sign in, optional 2FA (SRP).
//!
//! The sender pool runner is required to drive network I/O, but the updates
//! stream is deliberately NOT started here. The session file is the hand-off
//! point for a later `Client::stream_updates` consumer.

use std::io::{self, BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context as _, Result};
use grammers_client::sender::SenderPool;
use grammers_client::session::storages::SqliteSession;
use grammers_client::{Client, SignInError};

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

/// Create the parent directory and pre-create the session file with 0600.
///
/// On Unix the file is created with `0600` *before* SQLite opens it, so the
/// auth-key BLOB is not world-readable. On Windows protection is inherited
/// from the `%LOCALAPPDATA%` ACL, so no explicit permission bits are set.
pub(crate) fn prepare_session_file(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create session directory {}", parent.display()))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .with_context(|| format!("create session file {}", path.display()))?;
    }

    Ok(())
}

/// Verify the session was really persisted: file exists and is non-empty.
pub(crate) fn verify_session_file(path: &Path) -> Result<()> {
    let meta = std::fs::metadata(path).context("stat session file after login")?;
    if meta.len() == 0 {
        bail!("session file is empty after login");
    }
    Ok(())
}

/// Perform a full login against Telegram, persisting the auth key in SQLite.
///
/// `code_provider` and `password_provider` are called only when the flow needs
/// a code / 2FA password. Neither the code nor the password is ever logged.
/// The updates stream is not started: callers must persist the session before
/// starting `Client::stream_updates` in a later stage.
pub async fn login(
    api_id: i32,
    api_hash: &str,
    phone: &str,
    session_path: &Path,
    code_provider: impl Fn() -> Result<String> + Send + Sync,
    password_provider: impl Fn() -> Result<String> + Send + Sync,
) -> Result<()> {
    prepare_session_file(session_path)?;

    let session = Arc::new(
        SqliteSession::open(session_path)
            .await
            .context("open sqlite session")?,
    );
    let SenderPool { runner, handle, .. } = SenderPool::new(Arc::clone(&session), api_id);
    let client = Client::new(handle);
    let runner_task = tokio::spawn(runner.run());

    let token = client
        .request_login_code(phone, api_hash)
        .await
        .context("request login code")?;
    let code = code_provider().context("read login code")?;

    match client.sign_in(&token, code.trim()).await {
        Ok(_) => {}
        Err(SignInError::PasswordRequired(password_token)) => {
            let password = password_provider().context("read 2fa password")?;
            client
                .check_password(password_token, password.trim())
                .await
                .context("check 2fa password")?;
        }
        Err(err) => return Err(err).context("sign in"),
    }

    runner_task.abort();
    verify_session_file(session_path)
}

/// Interactive wrapper: read code/password from stdin and log in.
///
/// Returns the path of the persisted session so the next stage can reopen it.
pub async fn login_interactive(
    api_id: i32,
    api_hash: &str,
    phone: &str,
) -> Result<PathBuf> {
    let session_path = resolve_session_path(
        std::env::var("TG_SESSION_PATH").ok().as_deref(),
        &dirs::data_dir().expect("no data dir"),
    );

    let code_provider = || {
        print!("Code: ");
        io::stdout().flush()?;
        let mut line = String::new();
        io::stdin().lock().read_line(&mut line)?;
        Ok(line)
    };
    let password_provider = || {
        print!("2FA password: ");
        io::stdout().flush()?;
        let mut line = String::new();
        io::stdin().lock().read_line(&mut line)?;
        Ok(line)
    };

    login(
        api_id,
        api_hash,
        phone,
        &session_path,
        code_provider,
        password_provider,
    )
    .await?;
    Ok(session_path)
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
