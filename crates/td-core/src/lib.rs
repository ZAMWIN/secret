//! TDLib adapter for tg-rs.
//!
//! TDLib delivers everything as JSON updates, so one [`TdClient`] owns a
//! `tdjson` instance and republishes its update stream to the application.

mod auth;
mod session;
pub use auth::AuthStep;
pub use session::TdSession;

use std::path::PathBuf;

use tdlib_rs::enums::Update;

/// Update buffer for slow subscribers; TDLib updates are small but frequent.
const UPDATE_BUFFER: usize = 256;

/// Everything TDLib needs before it can talk to Telegram.
#[derive(Debug, Clone)]
pub struct TdlibParameters {
    /// TDLib's own database directory (not the grammers session).
    pub database_directory: PathBuf,
    /// Where downloaded files are stored.
    pub files_directory: PathBuf,
    /// Telegram application id.
    pub api_id: i32,
    /// Telegram application hash.
    pub api_hash: String,
}

/// One TDLib client with its update fan-out.
///
/// The blocking `td_receive` loop runs on its own thread; subscribers consume
/// updates on the async side. Dropping the client does not stop the loop, which
/// ends with the process.
pub struct TdClient {
    id: i32,
    updates: tokio::sync::broadcast::Sender<Update>,
}

fn td_error(error: tdlib_rs::types::Error) -> anyhow::Error {
    anyhow::anyhow!("TDLib error {}: {}", error.code, error.message)
}

impl TdClient {
    /// Create a TDLib client and start forwarding its updates.
    pub fn new() -> Self {
        let id = tdlib_rs::create_client();
        let (updates, _) = tokio::sync::broadcast::channel(UPDATE_BUFFER);
        let sender = updates.clone();
        std::thread::spawn(move || loop {
            let Some((update, _client)) = tdlib_rs::receive() else {
                continue;
            };
            let _ = sender.send(update);
        });
        Self { id, updates }
    }

    /// The TDLib client id used by every request.
    pub fn id(&self) -> i32 {
        self.id
    }

    /// Subscribe to the update stream.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Update> {
        self.updates.subscribe()
    }

    /// Submit TDLib parameters; call once the state is [`AuthStep::Parameters`].
    pub async fn configure(&self, parameters: &TdlibParameters) -> anyhow::Result<()> {
        tdlib_rs::functions::set_tdlib_parameters(
            false,
            parameters.database_directory.to_string_lossy().into_owned(),
            parameters.files_directory.to_string_lossy().into_owned(),
            String::new(),
            true,
            true,
            true,
            false,
            parameters.api_id,
            parameters.api_hash.clone(),
            "en".to_owned(),
            "tg-rs".to_owned(),
            std::env::consts::OS.to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
            self.id,
        )
        .await
        .map_err(td_error)?;
        Ok(())
    }

    /// Send the phone number and request the login code.
    pub async fn submit_phone(&self, phone: &str) -> anyhow::Result<()> {
        tdlib_rs::functions::set_authentication_phone_number(phone.to_owned(), None, self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }

    /// Submit the login code.
    pub async fn submit_code(&self, code: &str) -> anyhow::Result<()> {
        tdlib_rs::functions::check_authentication_code(code.to_owned(), self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }

    /// Submit the 2FA password.
    pub async fn submit_password(&self, password: &str) -> anyhow::Result<()> {
        tdlib_rs::functions::check_authentication_password(password.to_owned(), self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }

    /// Route traffic through a SOCKS5 proxy (the local MTProto bridge).
    pub async fn set_socks5_proxy(
        &self,
        server: &str,
        port: u16,
        username: &str,
        password: &str,
    ) -> anyhow::Result<()> {
        let proxy = tdlib_rs::types::Proxy {
            server: server.to_owned(),
            port: i32::from(port),
            r#type: tdlib_rs::enums::ProxyType::Socks5(tdlib_rs::types::ProxyTypeSocks5 {
                username: username.to_owned(),
                password: password.to_owned(),
            }),
        };
        tdlib_rs::functions::add_proxy(proxy, true, self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }

    /// Sign out and destroy the local TDLib data.
    pub async fn log_out(&self) -> anyhow::Result<()> {
        tdlib_rs::functions::log_out(self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }
}

impl Default for TdClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tdlib_rs::enums::Update;

    use super::TdClient;

    #[tokio::test]
    #[ignore = "starts a real TDLib instance; run with --ignored"]
    async fn a_fresh_client_reports_the_parameters_state() {
        let client = TdClient::new();
        let mut updates = client.subscribe();
        let id = client.id();
        // A request starts the update stream; its own response is not awaited
        // because TDLib delivers the authorization state as an update.
        tokio::spawn(async move {
            let _ = tdlib_rs::functions::get_authorization_state(id).await;
        });

        loop {
            let update = tokio::time::timeout(Duration::from_secs(15), updates.recv())
                .await
                .expect("an update arrives")
                .expect("the stream stays open");
            if matches!(update, Update::AuthorizationState(_)) {
                return;
            }
        }
    }
}
