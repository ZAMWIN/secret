//! Sign-in driver over one TDLib client.
//!
//! TDLib reports authorization as an update stream. [`TdSession`] consumes it,
//! submits the TDLib parameters automatically, and exposes one UI step at a
//! time; the phone, code and password calls just forward to TDLib.

use tdlib_rs::enums::Update;

use crate::auth::AuthStep;
use crate::{TdClient, TdlibParameters, UpdateStream};

/// One TDLib client plus its authorization progress.
pub struct TdSession {
    client: TdClient,
    updates: UpdateStream,
    parameters: TdlibParameters,
    step: AuthStep,
    proxy: Option<(String, u16)>,
    requested: bool,
}

impl TdSession {
    /// Create a TDLib client. Nothing is submitted until [`Self::next_step`].
    pub fn new(parameters: TdlibParameters) -> Self {
        Self::with_client(TdClient::new(), parameters)
    }

    /// A session on the process-wide client, so reconnects keep one instance.
    pub async fn shared(parameters: TdlibParameters) -> Self {
        Self::with_client(TdClient::shared().await, parameters)
    }

    /// A session over an existing client.
    pub fn with_client(client: TdClient, parameters: TdlibParameters) -> Self {
        let updates = client.subscribe();
        Self {
            client,
            updates,
            parameters,
            step: AuthStep::Parameters,
            proxy: None,
            requested: false,
        }
    }

    /// Route the connection through a SOCKS5 proxy (the local bridge).
    pub fn set_proxy(&mut self, server: impl Into<String>, port: u16) {
        self.proxy = Some((server.into(), port));
    }

    /// The TDLib client, for requests that do not belong to sign-in.
    pub fn client(&self) -> &TdClient {
        &self.client
    }

    /// The last reported step.
    pub fn step(&self) -> &AuthStep {
        &self.step
    }

    /// Wait for the next authorization step, submitting parameters once.
    ///
    /// # Errors
    ///
    /// Returns an error when the update stream closes or TDLib rejects a call.
    pub async fn next_step(&mut self) -> anyhow::Result<AuthStep> {
        // TDLib only starts sending updates after the first request. The
        // response is not awaited: the state arrives as an update.
        if !self.requested {
            self.requested = true;
            let id = self.client.id();
            // TDLib logs full request contents at higher verbosity, which can
            // include message text and credentials; keep errors only.
            tokio::spawn(async move {
                let _ = tdlib_rs::functions::set_log_verbosity_level(1, id).await;
            });
            tokio::spawn(async move {
                let _ = tdlib_rs::functions::get_authorization_state(id).await;
            });
        }
        loop {
            let update = self
                .updates
                .recv()
                .await
                .map_err(|_| anyhow::anyhow!("TDLib update stream closed"))?;
            let Update::AuthorizationState(update) = update else {
                continue;
            };
            let step = AuthStep::from_state(&update.authorization_state);
            if step == AuthStep::Parameters {
                // TDLib does not answer addProxy before its parameters are set.
                self.client.configure(&self.parameters).await?;
                if let Some((server, port)) = &self.proxy {
                    self.client.set_socks5_proxy(server, *port, "", "").await?;
                }
            }
            self.step = step.clone();
            if step == AuthStep::Closed {
                // TDLib has closed this client; the next connect needs a new one.
                TdClient::reset_shared().await;
            }
            return Ok(step);
        }
    }

    /// Send the phone number and request the login code.
    ///
    /// The response is not awaited: TDLib reports the next authorization state
    /// as an update. Awaiting the response can hang when the network is down,
    /// which would leave the login screen waiting forever.
    pub async fn submit_phone(&self, phone: &str) -> anyhow::Result<()> {
        let id = self.client.id();
        let phone = phone.to_owned();
        tokio::spawn(async move {
            let _ = tdlib_rs::functions::set_authentication_phone_number(phone, None, id).await;
        });
        Ok(())
    }

    /// Submit the login code.
    pub async fn submit_code(&self, code: &str) -> anyhow::Result<()> {
        let id = self.client.id();
        let code = code.to_owned();
        tokio::spawn(async move {
            let _ = tdlib_rs::functions::check_authentication_code(code, id).await;
        });
        Ok(())
    }

    /// Submit the 2FA password.
    pub async fn submit_password(&self, password: &str) -> anyhow::Result<()> {
        let id = self.client.id();
        let password = password.to_owned();
        tokio::spawn(async move {
            let _ = tdlib_rs::functions::check_authentication_password(password, id).await;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{AuthStep, TdSession, TdlibParameters};

    #[tokio::test]
    #[ignore = "starts a real TDLib instance; run with --ignored --test-threads=1"]
    async fn a_session_moves_from_parameters_to_the_phone_step() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let directory = std::env::temp_dir().join(format!("td-core-{stamp}"));
        let parameters = TdlibParameters {
            database_directory: directory.join("db"),
            files_directory: directory.join("files"),
            api_id: 1,
            api_hash: "0".repeat(32),
        };
        let mut session = TdSession::new(parameters);

        let parameters_step = tokio::time::timeout(Duration::from_secs(30), session.next_step())
            .await
            .expect("the parameters state arrives")
            .expect("TDLib accepts the parameters");
        assert_eq!(parameters_step, AuthStep::Parameters);

        let phone_step = tokio::time::timeout(Duration::from_secs(30), session.next_step())
            .await
            .expect("the phone state arrives")
            .expect("the update stream stays open");
        assert_eq!(phone_step, AuthStep::Phone);

        let _ = std::fs::remove_dir_all(directory);
    }
}
