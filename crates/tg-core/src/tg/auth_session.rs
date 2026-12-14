//! Step-based authentication for the GUI.
//!
//! Unlike [`super::auth::login`], which blocks on stdin providers, this module
//! keeps the login state in an [`AuthSession`] and exposes one async method per
//! UI step. The network runner stays alive for the whole flow; the SQLite
//! session file is the hand-off point for a later `stream_updates` consumer.
//! Neither the phone code nor the 2FA password is ever logged.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context as _, Result};
use grammers_client::client::{LoginToken, PasswordToken};
use grammers_client::sender::SenderPool;
use grammers_client::session::storages::SqliteSession;
use grammers_client::session::updates::UpdatesLike;
use grammers_client::{tl, Client, SignInError};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinSet;

use super::auth::{connection_params, prepare_session_file, verify_session_file};

/// The step the UI should show after an authentication call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthStep {
    /// Ask the user for the code sent to their phone.
    CodeRequired,
    /// Ask the user for the 2FA (SRP) password.
    PasswordRequired,
    /// Login complete; the session has been persisted.
    LoggedIn,
}

/// Internal phase, including the initial "phone not submitted yet" state that
/// [`AuthStep`] deliberately does not expose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    PhoneRequired,
    CodeRequired,
    PasswordRequired,
    Done,
}

impl Phase {
    /// Advance after a phone number was accepted.
    fn after_phone(self) -> Result<Self> {
        match self {
            Self::PhoneRequired => Ok(Self::CodeRequired),
            _ => bail!("phone number already submitted"),
        }
    }

    /// Advance after a code was accepted, choosing 2FA when requested.
    fn after_code(self, password_required: bool) -> Result<Self> {
        match (self, password_required) {
            (Self::CodeRequired, false) => Ok(Self::Done),
            (Self::CodeRequired, true) => Ok(Self::PasswordRequired),
            _ => bail!("no login code has been requested"),
        }
    }

    /// Advance after a 2FA password was accepted.
    fn after_password(self) -> Result<Self> {
        match self {
            Self::PasswordRequired => Ok(Self::Done),
            _ => bail!("2fa password is not required"),
        }
    }

    /// Map the internal phase to the public UI step.
    const fn public(self) -> Option<AuthStep> {
        match self {
            Self::PhoneRequired => None,
            Self::CodeRequired => Some(AuthStep::CodeRequired),
            Self::PasswordRequired => Some(AuthStep::PasswordRequired),
            Self::Done => Some(AuthStep::LoggedIn),
        }
    }
}

/// Mutable state exchanged between the UI steps; tokens are kept because
/// grammers needs the original token objects for the next call.
struct FlowState {
    phase: Phase,
    login_token: Option<LoginToken>,
    password_token: Option<PasswordToken>,
}

/// A login flow driven by the GUI, one submission at a time.
///
/// The sender-pool runner is aborted on drop, so the caller does not have to
/// remember to shut it down when the window closes.
pub struct AuthSession {
    client: Client,
    // Kept alive so the runner can persist DC options and the auth key.
    _session: Arc<SqliteSession>,
    session_path: PathBuf,
    api_hash: String,
    runner: JoinSet<()>,
    state: Mutex<FlowState>,
    /// The single updates receiver from the sender pool. It is taken once by
    /// the live update stream; a reconnect rebuilds the whole session.
    updates: Mutex<Option<mpsc::Receiver<UpdatesLike>>>,
}

impl AuthSession {
    /// Open (or create) the SQLite session and start the network runner.
    ///
    /// An already authorized session skips all login steps; `current_step`
    /// then reports [`AuthStep::LoggedIn`].
    ///
    /// # Errors
    /// Fails if local storage or the protocol client cannot be initialized.
    pub async fn connect(api_id: i32, api_hash: &str, session_path: &Path) -> Result<Self> {
        prepare_session_file(session_path)?;

        let session = Arc::new(
            SqliteSession::open(session_path)
                .await
                .context("open sqlite session")?,
        );
        let SenderPool {
            runner,
            handle,
            updates,
            ..
        } = SenderPool::with_configuration(Arc::clone(&session), api_id, connection_params());
        let client = Client::new(handle);
        let mut runner_tasks = JoinSet::new();
        runner_tasks.spawn(runner.run());

        let phase = if client
            .is_authorized()
            .await
            .context("check authorization")?
        {
            Phase::Done
        } else {
            Phase::PhoneRequired
        };

        Ok(Self {
            client,
            _session: session,
            session_path: session_path.to_path_buf(),
            api_hash: api_hash.to_owned(),
            runner: runner_tasks,
            state: Mutex::new(FlowState {
                phase,
                login_token: None,
                password_token: None,
            }),
            updates: Mutex::new(Some(updates)),
        })
    }

    /// Return the current step, or `None` when a phone number is still needed.
    pub async fn current_step(&self) -> Option<AuthStep> {
        self.state.lock().await.phase.public()
    }

    /// Stop network work and release SQLite before deleting the local session.
    pub async fn shutdown(mut self) {
        self.runner.shutdown().await;
    }

    /// Clone the authorized client for protocol requests.
    ///
    /// The runner and the session are owned by `self`; callers may use the
    /// returned handle for the whole lifetime of the application without ever
    /// dropping the session (which would abort the network runner).
    pub fn client(&self) -> Client {
        self.client.clone()
    }

    /// Take the one-shot updates receiver for `Client::stream_updates`.
    ///
    /// Returns `None` on a second call: the receiver can only be consumed once
    /// per sender pool. Callers must reconnect to obtain a fresh one.
    pub async fn take_updates(&self) -> Option<mpsc::Receiver<UpdatesLike>> {
        self.updates.lock().await.take()
    }

    /// Request a login code for `phone`. Never logs the phone number.
    ///
    /// # Errors
    /// Fails on an invalid sign-in step or a rejected phone request.
    pub async fn submit_phone(&self, phone: &str) -> Result<AuthStep> {
        let phone = phone.trim();
        if phone.is_empty() {
            bail!("phone number is empty");
        }

        let mut state = self.state.lock().await;
        let next = state.phase.after_phone()?;
        let token = self
            .client
            .request_login_code(phone, &self.api_hash)
            .await
            .context("request login code")?;
        state.login_token = Some(token);
        state.phase = next;
        Ok(AuthStep::CodeRequired)
    }

    /// Submit the login code. An invalid code keeps the flow on the code step.
    /// Never logs the code.
    ///
    /// # Errors
    /// Fails on an invalid sign-in step or a rejected code.
    pub async fn submit_code(&self, code: &str) -> Result<AuthStep> {
        let mut state = self.state.lock().await;
        let token = state
            .login_token
            .take()
            .context("no login code has been requested")?;

        match self.client.sign_in(&token, code.trim()).await {
            Ok(_) => {
                state.phase = state.phase.after_code(false)?;
                verify_session_file(&self.session_path)?;
                Ok(AuthStep::LoggedIn)
            }
            Err(SignInError::PasswordRequired(password_token)) => {
                state.password_token = Some(password_token);
                state.phase = state.phase.after_code(true)?;
                Ok(AuthStep::PasswordRequired)
            }
            Err(err) => {
                state.login_token = Some(token);
                Err(err).context("sign in")
            }
        }
    }

    /// Submit the 2FA password. An invalid password keeps the flow on the
    /// password step. Never logs the password.
    ///
    /// # Errors
    /// Fails if the password challenge cannot be obtained or verified.
    pub async fn submit_password(&self, pass: &str) -> Result<AuthStep> {
        let mut state = self.state.lock().await;
        let next = state.phase.after_password()?;
        let token = if let Some(token) = state.password_token.take() {
            token
        } else {
            // Grammers consumes the token on transport/RPC errors. Obtain fresh SRP parameters on retry.
            let password: tl::types::account::Password = self
                .client
                .invoke(&tl::functions::account::GetPassword {})
                .await
                .context("refresh 2fa parameters")?
                .into();
            anyhow::ensure!(
                password.has_password
                    && password.current_algo.is_some()
                    && password.srp_id.is_some()
                    && password.srp_b.is_some(),
                "missing 2fa parameters"
            );
            PasswordToken::new(password)
        };

        match self.client.check_password(token, pass).await {
            Ok(_) => {
                state.phase = next;
                verify_session_file(&self.session_path)?;
                Ok(AuthStep::LoggedIn)
            }
            Err(SignInError::InvalidPassword(token)) => {
                state.password_token = Some(token);
                bail!("invalid password")
            }
            Err(err) => Err(err).context("check 2fa password"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AuthStep, Phase};

    #[test]
    fn phone_must_precede_code() {
        assert!(Phase::PhoneRequired.after_phone().is_ok());
        assert!(Phase::CodeRequired.after_phone().is_err());
        assert!(Phase::Done.after_phone().is_err());
    }

    #[test]
    fn code_chooses_password_step_only_when_required() {
        assert_eq!(Phase::CodeRequired.after_code(false).unwrap(), Phase::Done);
        assert_eq!(
            Phase::CodeRequired.after_code(true).unwrap(),
            Phase::PasswordRequired
        );
        assert!(Phase::PhoneRequired.after_code(false).is_err());
    }

    #[test]
    fn password_completes_the_flow() {
        assert_eq!(
            Phase::PasswordRequired.after_password().unwrap(),
            Phase::Done
        );
        assert!(Phase::CodeRequired.after_password().is_err());
    }

    #[test]
    fn public_steps_match_the_ui_screens() {
        assert_eq!(Phase::PhoneRequired.public(), None);
        assert_eq!(Phase::CodeRequired.public(), Some(AuthStep::CodeRequired));
        assert_eq!(
            Phase::PasswordRequired.public(),
            Some(AuthStep::PasswordRequired)
        );
        assert_eq!(Phase::Done.public(), Some(AuthStep::LoggedIn));
    }
}
