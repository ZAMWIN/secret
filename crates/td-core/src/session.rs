//! Sign-in driver over one `TDLib` client.
//!
//! `TDLib` reports authorization as an update stream. [`TdSession`] consumes it,
//! submits the `TDLib` parameters automatically, and exposes one UI step at a
//! time; the phone, code and password calls just forward to `TDLib`.

use tdlib_rs::enums::Update;

use crate::auth::AuthStep;
use crate::{TdClient, TdlibParameters, UpdateStream};

/// One `TDLib` client plus its authorization progress.
pub struct TdSession {
    client: TdClient,
    updates: UpdateStream,
    parameters: TdlibParameters,
    step: AuthStep,
    step_reported: bool,
    configured: bool,
    proxy: Option<(String, u16, String, String)>,
    mtproto_proxy: Option<(String, u16, String)>,
    direct: bool,
    proxy_applied: bool,
    requested: bool,
    pending: Option<tokio::sync::oneshot::Receiver<anyhow::Result<()>>>,
    version_checked: bool,
}

impl TdSession {
    /// Create a `TDLib` client. Nothing is submitted until [`Self::next_step`].
    #[must_use]
    pub fn new(parameters: TdlibParameters) -> Self {
        Self::with_client(TdClient::new(), parameters)
    }

    /// A session on the process-wide client, so reconnects keep one instance.
    pub async fn shared(parameters: TdlibParameters) -> Self {
        Self::with_client(TdClient::shared().await, parameters)
    }

    /// A session over an existing client.
    #[must_use]
    pub fn with_client(client: TdClient, parameters: TdlibParameters) -> Self {
        let updates = client.subscribe();
        Self {
            client,
            updates,
            parameters,
            step: AuthStep::Parameters,
            step_reported: false,
            configured: false,
            proxy: None,
            mtproto_proxy: None,
            direct: false,
            proxy_applied: false,
            requested: false,
            pending: None,
            version_checked: false,
        }
    }

    /// Route the connection through a SOCKS5 proxy (the local bridge).
    pub fn set_proxy(&mut self, server: impl Into<String>, port: u16) {
        self.set_proxy_with_auth(server, port, "", "");
    }

    /// Route the connection through a SOCKS5 proxy with credentials.
    /// Credentials are handed to `TDLib` only; they are never logged.
    pub fn set_proxy_with_auth(
        &mut self,
        server: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        password: impl Into<String>,
    ) {
        self.proxy = Some((server.into(), port, username.into(), password.into()));
    }

    /// Route the connection through an `MTProto` proxy natively in `TDLib`.
    /// Used when no SOCKS5 URL is configured; takes precedence below SOCKS5.
    pub fn set_mtproto_proxy(
        &mut self,
        server: impl Into<String>,
        port: u16,
        secret: impl Into<String>,
    ) {
        self.mtproto_proxy = Some((server.into(), port, secret.into()));
    }

    /// Connect directly, disabling any proxy a previous session on the
    /// shared client may have registered.
    pub const fn set_direct(&mut self) {
        self.direct = true;
    }

    /// The `TDLib` client, for requests that do not belong to sign-in.
    #[must_use]
    pub const fn client(&self) -> &TdClient {
        &self.client
    }

    /// The last reported step.
    #[must_use]
    pub const fn step(&self) -> &AuthStep {
        &self.step
    }

    /// Wait for the next authorization step, submitting parameters once.
    ///
    /// # Errors
    ///
    /// Returns an error when the update stream closes or `TDLib` rejects a call.
    pub async fn next_step(&mut self) -> anyhow::Result<AuthStep> {
        if !self.version_checked {
            self.version_checked = true;
            self.client.check_version().await?;
        }
        // A current-state response synthesized into the loop below. On a
        // fresh client the state also arrives as an update, but on a reused
        // shared client (reconnect / proxy toggle) the state is unchanged
        // and only this response carries it — discarding it hangs the new
        // session on the default Parameters step until the caller's timeout.
        let mut synthesized: Option<Update> = None;
        if !self.requested {
            self.requested = true;
            let id = self.client.id();
            // TDLib logs full request contents at higher verbosity, which can
            // include message text and credentials; keep errors only. The
            // verbosity call is local and bounded, and must land before the
            // state query below so that query cannot race it.
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                tdlib_rs::functions::set_log_verbosity_level(1, id),
            )
            .await;
            if let Ok(Ok(state)) = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                tdlib_rs::functions::get_authorization_state(id),
            )
            .await
            {
                synthesized = Some(Update::AuthorizationState(
                    tdlib_rs::types::UpdateAuthorizationState {
                        authorization_state: state,
                    },
                ));
            }
            // On timeout/error, fall through to the update stream as before.
        }
        enum AuthWait {
            Update(Box<Result<Update, tokio::sync::broadcast::error::RecvError>>),
            Request(Result<anyhow::Result<()>, tokio::sync::oneshot::error::RecvError>),
        }
        loop {
            let update = if let Some(update) = synthesized.take() {
                update
            } else if let Some(mut request) = self.pending.take() {
                // Race the auth request answer against the next state update:
                // a fast rejection (wrong code, FLOOD_WAIT) fails immediately
                // instead of after the caller's timeout, while an accepted
                // request keeps waiting for the state update as before.
                let outcome = tokio::select! {
                    biased;
                    result = &mut request => AuthWait::Request(result),
                    update = self.updates.recv() => AuthWait::Update(Box::new(update)),
                };
                match outcome {
                    AuthWait::Update(update) => {
                        self.pending = Some(request);
                        (*update).map_err(|_| anyhow::anyhow!("TDLib update stream closed"))?
                    }
                    AuthWait::Request(Ok(Err(error))) => return Err(error),
                    AuthWait::Request(_) => self
                        .updates
                        .recv()
                        .await
                        .map_err(|_| anyhow::anyhow!("TDLib update stream closed"))?,
                }
            } else {
                self.updates
                    .recv()
                    .await
                    .map_err(|_| anyhow::anyhow!("TDLib update stream closed"))?
            };
            if let Update::ConnectionState(state) = &update {
                tracing::debug!(
                    connection_state = connection_state_name(&state.state),
                    "TDLib connection state"
                );
            }
            let Update::AuthorizationState(update) = update else {
                continue;
            };
            let step = AuthStep::from_state(&update.authorization_state);
            // AuthStep carries no secrets (Other is a variant name only).
            tracing::debug!(step = ?step, "TDLib authorization state");
            // The synthesized current state may duplicate an update already
            // queued for this subscription; an unchanged step is not a next
            // step, so skip it instead of returning it twice.
            if self.step_reported && step == self.step {
                continue;
            }
            if step == AuthStep::Parameters && !self.configured {
                // TDLib does not answer addProxy before its parameters are set.
                self.client.configure(&self.parameters).await?;
                self.configured = true;
            }
            if !self.proxy_applied {
                let socks = self.proxy.clone();
                let mtproto = self.mtproto_proxy.clone();
                let target = socks
                    .as_ref()
                    .map(|(server, port, _username, _password)| (server.clone(), *port))
                    .or_else(|| {
                        mtproto
                            .as_ref()
                            .map(|(server, port, _secret)| (server.clone(), *port))
                    });
                if let Some((server, port)) = target {
                    // Fast, named failure when the local proxy is not there
                    // at all, instead of a generic sign-in timeout later.
                    // (An accepted socket does not prove the upstream works;
                    // the connection-state log above shows that next.)
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        tokio::net::TcpStream::connect((server.as_str(), port)),
                    )
                    .await
                    {
                        Ok(Ok(_stream)) => {}
                        Ok(Err(error)) => {
                            return Err(anyhow::anyhow!(
                                "Proxy at {server}:{port} is unreachable: {error}"
                            ));
                        }
                        Err(_) => {
                            return Err(anyhow::anyhow!(
                                "Proxy at {server}:{port} did not answer within 5s"
                            ));
                        }
                    }
                    if let Some((server, port, username, password)) = socks {
                        self.client
                            .set_socks5_proxy(&server, port, &username, &password)
                            .await?;
                        tracing::debug!(route = "socks", %server, port, "proxy route applied");
                    } else if let Some((server, port, secret)) = mtproto {
                        self.client
                            .set_mtproto_proxy(&server, port, &secret)
                            .await?;
                        tracing::debug!(route = "mtproto", %server, port, "proxy route applied");
                    }
                    self.proxy_applied = true;
                } else if self.direct {
                    self.client.disable_all_proxies().await?;
                    tracing::debug!(route = "direct", "proxy route applied");
                    self.proxy_applied = true;
                }
            }
            self.step = step.clone();
            self.step_reported = true;
            if step == AuthStep::Closed {
                // TDLib has closed this client; the next connect needs a new one.
                TdClient::reset_shared().await;
            }
            return Ok(step);
        }
    }

    /// Sign out and wait until `TDLib` closes this client, then forget the
    /// shared client so the next connect builds a fresh one. Without the
    /// wait, a reconnect could subscribe after the close update was emitted
    /// and retry the dead client forever.
    ///
    /// # Errors
    /// Fails if the client rejects the logout request.
    pub async fn sign_out(&mut self) -> anyhow::Result<()> {
        self.client.log_out().await?;
        let _ = Box::pin(tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.next_step(),
        ))
        .await;
        TdClient::reset_shared().await;
        Ok(())
    }

    /// Send the phone number and request the login code.
    ///
    /// The request runs in the background, but its answer is kept: an
    /// immediate rejection is returned by the next [`Self::next_step`] call
    /// instead of being mistaken for a network hang, while an accepted
    /// request still reports progress as an authorization update.
    pub fn submit_phone(&mut self, phone: &str) {
        let id = self.client.id();
        let phone = phone.to_owned();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let result = tdlib_rs::functions::set_authentication_phone_number(phone, None, id)
                .await
                .map_err(crate::td_error);
            let _ = sender.send(result);
        });
        self.pending = Some(receiver);
    }

    /// Submit the login code.
    pub fn submit_code(&mut self, code: &str) {
        let id = self.client.id();
        let code = code.to_owned();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let result = tdlib_rs::functions::check_authentication_code(code, id)
                .await
                .map_err(crate::td_error);
            let _ = sender.send(result);
        });
        self.pending = Some(receiver);
    }

    /// Request QR-code authentication. The login link itself arrives as
    /// the next authorization state (`WaitOtherDeviceConfirmation`),
    /// never in this call's response; the pending race in `next_step`
    /// surfaces request errors exactly like the other submits.
    pub fn request_qr_code(&mut self) {
        let id = self.client.id();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let result = tdlib_rs::functions::request_qr_code_authentication(Vec::new(), id)
                .await
                .map_err(crate::td_error);
            let _ = sender.send(result);
        });
        self.pending = Some(receiver);
    }

    /// Submit the 2FA password.
    pub fn submit_password(&mut self, password: &str) {
        let id = self.client.id();
        let password = password.to_owned();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let result = tdlib_rs::functions::check_authentication_password(password, id)
                .await
                .map_err(crate::td_error);
            let _ = sender.send(result);
        });
        self.pending = Some(receiver);
    }
}

/// Static name for a connection state; used only for diagnostics logs.
const fn connection_state_name(state: &tdlib_rs::enums::ConnectionState) -> &'static str {
    match state {
        tdlib_rs::enums::ConnectionState::WaitingForNetwork => "waiting-for-network",
        tdlib_rs::enums::ConnectionState::ConnectingToProxy => "connecting-to-proxy",
        tdlib_rs::enums::ConnectionState::Connecting => "connecting",
        tdlib_rs::enums::ConnectionState::Updating => "updating",
        tdlib_rs::enums::ConnectionState::Ready => "ready",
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
            use_test_dc: false,
        };
        let mut session = TdSession::new(parameters);

        let parameters_step = Box::pin(tokio::time::timeout(
            Duration::from_secs(30),
            session.next_step(),
        ))
        .await
        .expect("the parameters state arrives")
        .expect("TDLib accepts the parameters");
        assert_eq!(parameters_step, AuthStep::Parameters);

        let phone_step = Box::pin(tokio::time::timeout(
            Duration::from_secs(30),
            session.next_step(),
        ))
        .await
        .expect("the phone state arrives")
        .expect("the update stream stays open");
        assert_eq!(phone_step, AuthStep::Phone);

        let _ = std::fs::remove_dir_all(directory);
    }
}
