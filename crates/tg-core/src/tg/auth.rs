//! Phone login flow: request code, sign in, optional 2FA (SRP).
//!
//! The sender pool runner is required to drive network I/O, but the updates
//! stream is deliberately NOT started here. The session file is the hand-off
//! point for a later `Client::stream_updates` consumer.

use std::io::{self, BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context as _, Result};
use grammers_client::sender::{ConnectionParams, SenderPool};
use grammers_client::session::storages::SqliteSession;
use grammers_client::{Client, SignInError};
use grammers_mtproto::transport::{Intermediate, Tagged, Transport};

/// Resolve the session file path.
///
/// A non-empty `env_path` (e.g. `TG_SESSION_PATH`) wins; otherwise the file
/// lives at `<data_dir>/tg-rs/session.sqlite`, per the project convention.
#[must_use]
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
        std::fs::create_dir_all(parent).context("create session directory")?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .context("create session file")?;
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

/// Build grammers connection parameters from the environment.
///
/// `TG_PROXY_URL` (when set) routes every datacenter through the local SOCKS5
/// bridge. The transport is forced to `intermediate`: the obfuscated2 init in
/// the bridge already carries its tag, so the data stream must not repeat it.
pub(crate) fn connection_params() -> ConnectionParams {
    ConnectionParams {
        proxy_url: normalize_proxy_url(std::env::var("TG_PROXY_URL").ok()),
        transport: Box::new(|| {
            let mut transport = Intermediate::new();
            let _ = transport.init_tag();
            Box::new(transport) as Box<dyn Transport + Send>
        }),
        ..Default::default()
    }
}

/// Ignore empty or whitespace-only proxy URLs rather than failing at connect.
fn normalize_proxy_url(raw: Option<String>) -> Option<String> {
    raw.map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
}

/// Perform a full login against Telegram, persisting the auth key in SQLite.
///
/// `code_provider` and `password_provider` are called only when the flow needs
/// a code / 2FA password. Neither the code nor the password is ever logged.
/// The updates stream is not started: callers must persist the session before
/// starting `Client::stream_updates` in a later stage.
///
/// # Errors
/// Fails on connection, input, or sign-in errors.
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
    let SenderPool { runner, handle, .. } =
        SenderPool::with_configuration(Arc::clone(&session), api_id, connection_params());
    let client = Client::new(handle);
    let mut runner_tasks = tokio::task::JoinSet::new();
    runner_tasks.spawn(runner.run());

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

    runner_tasks.shutdown().await;
    verify_session_file(session_path)
}

/// Interactive wrapper: read code/password from stdin and log in.
///
/// Returns the path of the persisted session so the next stage can reopen it.
///
/// # Errors
/// Fails if prompting, connecting or completing sign-in fails.
pub async fn login_interactive(api_id: i32, api_hash: &str, phone: &str) -> Result<PathBuf> {
    let data_dir = dirs::data_dir().context("no data dir")?;
    let session_path =
        resolve_session_path(std::env::var("TG_SESSION_PATH").ok().as_deref(), &data_dir);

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
    use super::{normalize_proxy_url, resolve_session_path};
    use std::path::Path;

    #[test]
    fn default_path_uses_data_dir() {
        let path = resolve_session_path(None, Path::new("/data"));
        assert_eq!(path, Path::new("/data/tg-rs/session.sqlite"));
    }

    #[test]
    fn empty_proxy_url_is_ignored() {
        assert_eq!(normalize_proxy_url(None), None);
        assert_eq!(normalize_proxy_url(Some("  ".into())), None);
        assert_eq!(
            normalize_proxy_url(Some(" socks5://127.0.0.1:1081 ".into())),
            Some("socks5://127.0.0.1:1081".into())
        );
    }
}
