//! Application layer: owns the UI event loop and drives login steps in tokio.
//! The UI never calls grammers; it only exchanges channel messages.

use std::sync::{mpsc, Arc};
use std::time::Duration;

use anyhow::{Context as _, Result};
use slint::{ComponentHandle as _, Timer, TimerMode};
use tokio::sync::RwLock;

mod requests;

use crate::tg::auth::resolve_session_path;
use crate::tg::{AuthSession, AuthStep, Client, DialogInfo};
use crate::ui::{self, AppEvent, AppWindow, UserAction};

/// How many conversations and messages to load per request.
const DIALOG_LIMIT: usize = 50;
const HISTORY_LIMIT: usize = 50;

/// State that lives for the whole time the application is running.
///
/// Only the tokio worker writes to it; the Slint thread receives snapshots via
/// [`AppEvent`]. Keeping the [`AuthSession`] here means the authorized client
/// and its network runner are never dropped after a successful login.
#[derive(Default)]
pub struct AppState {
    session: Option<Arc<AuthSession>>,
    /// Dialog snapshot used to resolve a clicked row to its peer.
    dialogs: Vec<DialogInfo>,
    /// Row currently open in the chat pane, if any.
    selected: Option<usize>,
}

impl AppState {
    /// Keep an authorized (or in-progress) session alive for later requests.
    fn remember(&mut self, session: Arc<AuthSession>) {
        self.session = Some(session);
    }

    /// Clone the client handle without holding the state lock across a request.
    fn client(&self) -> Option<Client> {
        self.session.as_ref().map(|session| session.client())
    }

    /// Replace the cached dialog snapshot after a successful fetch.
    fn set_dialogs(&mut self, dialogs: Vec<DialogInfo>) {
        self.dialogs = dialogs;
    }

    /// Look up the dialog behind a clicked row.
    fn dialog(&self, index: usize) -> Option<&DialogInfo> {
        self.dialogs.get(index)
    }

    /// Remember which dialog is open so the composer can send to it.
    fn set_selected(&mut self, index: usize) {
        self.selected = Some(index);
    }

    /// Currently open dialog row.
    fn selected(&self) -> Option<usize> {
        self.selected
    }
}

/// Create the window, start the 50 ms polling timer, and drive login steps
/// from a tokio task. The Slint event loop must stay on the main thread.
pub async fn run(api_id: i32, api_hash: &str) -> Result<()> {
    let (action_tx, action_rx) = mpsc::channel::<UserAction>();
    let (event_tx, event_rx) = mpsc::channel::<AppEvent>();

    let window = AppWindow::new().context("create main window")?;
    ui::attach_callbacks(&window, action_tx);

    let weak = window.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
        while let Ok(event) = event_rx.try_recv() {
            ui::apply_event(&weak, event);
        }
    });

    let session_path = resolve_session_path(
        std::env::var("TG_SESSION_PATH").ok().as_deref(),
        &dirs::data_dir().context("no data dir")?,
    );
    let state = Arc::new(RwLock::new(AppState::default()));
    let api_hash = api_hash.to_owned();
    let worker_state = Arc::clone(&state);
    let worker = tokio::spawn(async move {
        if let Err(err) = drive_login(
            api_id,
            &api_hash,
            &session_path,
            action_rx,
            event_tx,
            worker_state,
        )
        .await
        {
            tracing::error!(error = %err, "gui login task failed");
        }
    });

    window.run().context("run slint event loop")?;
    worker.abort();
    Ok(())
}

/// Connect, restore an existing session when possible, then consume UI actions.
async fn drive_login(
    api_id: i32,
    api_hash: &str,
    session_path: &std::path::Path,
    actions: mpsc::Receiver<UserAction>,
    events: mpsc::Sender<AppEvent>,
    state: Arc<RwLock<AppState>>,
) -> Result<()> {
    let status = if session_path.is_file() {
        "Restoring session..."
    } else {
        "Connecting to Telegram..."
    };
    let _ = events.send(AppEvent::Status(status.into()));
    let auth = AuthSession::connect(api_id, api_hash, session_path).await?;
    let step = auth.current_step().await;

    // Never drop the session after this point: it owns the network runner and
    // the auth key that every later request reuses. The worker keeps its own
    // Arc so the login steps can still drive the same session.
    let auth = Arc::new(auth);
    state.write().await.remember(Arc::clone(&auth));

    match step {
        Some(AuthStep::LoggedIn) => requests::show_dialogs(&state, &events).await,
        _ => {
            let _ = events.send(AppEvent::Status("Enter your phone number".into()));
        }
    }

    loop {
        match actions.try_recv() {
            Ok(UserAction::SubmitPhone(phone)) => {
                let _ = events.send(AppEvent::Status("Requesting code...".into()));
                report(auth.submit_phone(&phone).await, &events, &state).await;
            }
            Ok(UserAction::SubmitCode(code)) => {
                let _ = events.send(AppEvent::Status("Checking code...".into()));
                report(auth.submit_code(&code).await, &events, &state).await;
            }
            Ok(UserAction::SubmitPassword(password)) => {
                let _ = events.send(AppEvent::Status("Checking password...".into()));
                report(auth.submit_password(&password).await, &events, &state).await;
            }
            Ok(UserAction::BackToPhone) => {
                let _ = events.send(AppEvent::Screen(0));
                let _ = events.send(AppEvent::Status("Enter your phone number".into()));
            }
            Ok(UserAction::PickDialog(index)) => {
                requests::load_history(index, &state, &events).await;
            }
            Ok(UserAction::SendText(text)) => {
                let index = state.read().await.selected();
                requests::send_text(index, &text, &state, &events).await;
            }
            Err(mpsc::TryRecvError::Empty) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(mpsc::TryRecvError::Disconnected) => break,
        }
    }
    Ok(())
}

/// Push the next screen for a successful step, or a non-fatal error status.
/// Codes and passwords are never included in the status text.
async fn report(
    result: Result<AuthStep>,
    events: &mpsc::Sender<AppEvent>,
    state: &Arc<RwLock<AppState>>,
) {
    match result {
        Ok(step) => match step {
            AuthStep::CodeRequired => {
                let _ = events.send(AppEvent::Screen(1));
                let _ = events.send(AppEvent::Status("Code requested".into()));
            }
            AuthStep::PasswordRequired => {
                let _ = events.send(AppEvent::Screen(2));
                let _ = events.send(AppEvent::Status("2FA password required".into()));
            }
            AuthStep::LoggedIn => requests::show_dialogs(state, events).await,
        },
        Err(err) => status_error(err, events),
    }
}

/// Show a failure in the status bar without panicking or leaving the app.
fn status_error(err: impl std::fmt::Display, events: &mpsc::Sender<AppEvent>) {
    let message = err.to_string().replace(['\r', '\n'], " ");
    let _ = events.send(AppEvent::Status(format!("Error: {message}")));
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::{status_error, AppState};
    use crate::ui::AppEvent;

    #[test]
    fn state_starts_without_session() {
        let state = AppState::default();
        assert!(state.session.is_none());
        assert!(state.dialogs.is_empty());
        assert_eq!(state.selected(), None);
    }

    #[test]
    fn status_errors_stay_on_one_line() {
        let (tx, rx) = mpsc::channel();
        status_error("flood wait\ntry later", &tx);
        match rx.recv().expect("status event") {
            AppEvent::Status(text) => assert_eq!(text, "Error: flood wait try later"),
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
