//! Application layer: owns the UI event loop and drives login steps in tokio.
//! The UI never calls grammers; it only exchanges channel messages.

use std::sync::{mpsc, Arc};
use std::time::Duration;

use anyhow::{Context as _, Result};
use slint::{ComponentHandle as _, Timer, TimerMode};
use tokio::sync::RwLock;

use crate::tg::auth::resolve_session_path;
use crate::tg::{AuthSession, AuthStep};
use crate::ui::{self, AppEvent, AppWindow, ChatData, DialogData, UserAction};

/// State that lives for the whole time the application is running.
///
/// Only the tokio worker writes to it; the Slint thread receives snapshots via
/// [`AppEvent`]. Keeping the [`AuthSession`] here means the authorized client
/// and its network runner are never dropped after a successful login.
#[derive(Default)]
pub struct AppState {
    session: Option<Arc<AuthSession>>,
}

impl AppState {
    /// Keep an authorized (or in-progress) session alive for later requests.
    fn remember(&mut self, session: Arc<AuthSession>) {
        self.session = Some(session);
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
    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(50),
        move || {
            while let Ok(event) = event_rx.try_recv() {
                ui::apply_event(&weak, event);
            }
        },
    );

    let session_path = resolve_session_path(
        std::env::var("TG_SESSION_PATH").ok().as_deref(),
        &dirs::data_dir().context("no data dir")?,
    );
    let state = Arc::new(RwLock::new(AppState::default()));
    let api_hash = api_hash.to_owned();
    let worker_state = Arc::clone(&state);
    let worker = tokio::spawn(async move {
        if let Err(err) =
            drive_login(api_id, &api_hash, &session_path, action_rx, event_tx, worker_state).await
        {
            tracing::error!(error = %err, "gui login task failed");
        }
    });

    window.run().context("run slint event loop")?;
    worker.abort();
    Ok(())
}

/// Connect, then consume UI actions one at a time until the window closes.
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
        Some(AuthStep::LoggedIn) => signed_in(&events),
        _ => {
            let _ = events.send(AppEvent::Status("Enter your phone number".into()));
        }
    }

    loop {
        match actions.try_recv() {
            Ok(UserAction::SubmitPhone(phone)) => {
                let _ = events.send(AppEvent::Status("Requesting code...".into()));
                report(auth.submit_phone(&phone).await, &events);
            }
            Ok(UserAction::SubmitCode(code)) => {
                let _ = events.send(AppEvent::Status("Checking code...".into()));
                report(auth.submit_code(&code).await, &events);
            }
            Ok(UserAction::SubmitPassword(password)) => {
                let _ = events.send(AppEvent::Status("Checking password...".into()));
                report(auth.submit_password(&password).await, &events);
            }
            Ok(UserAction::BackToPhone) => {
                let _ = events.send(AppEvent::Screen(0));
                let _ = events.send(AppEvent::Status("Enter your phone number".into()));
            }
            Ok(UserAction::PickDialog(index)) => {
                let _ = events.send(AppEvent::Selected(index as i32));
            }
            Err(mpsc::TryRecvError::Empty) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(mpsc::TryRecvError::Disconnected) => break,
        }
    }
    Ok(())
}

/// Push the next screen for a successful step, or a generic error status.
/// Codes and passwords are never included in the status text.
fn report(result: Result<AuthStep>, events: &mpsc::Sender<AppEvent>) {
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
            AuthStep::LoggedIn => signed_in(events),
        },
        Err(err) => {
            let _ = events.send(AppEvent::Status(format!("Error: {err}")));
        }
    }
}

/// Switch to the dialog screen and seed it with mock data.
fn signed_in(events: &mpsc::Sender<AppEvent>) {
    let _ = events.send(AppEvent::Screen(3));
    let _ = events.send(AppEvent::Dialogs(mock_dialogs()));
    let _ = events.send(AppEvent::Status("Signed in".into()));
}

/// Five mock conversations for the walking skeleton.
fn mock_dialogs() -> Vec<DialogData> {
    vec![
        dialog("Saved Messages", 0, "Note to self"),
        dialog("Alice", 2, "Coffee tomorrow?"),
        dialog("Bob", 0, "Sent a photo"),
        dialog("Rust Chat", 5, "What about async?"),
        dialog("News", 1, "Daily digest"),
    ]
}

/// Build one mock dialog with alternating incoming/outgoing bubbles.
fn dialog(title: &str, unread: i32, topic: &str) -> DialogData {
    DialogData {
        title: title.into(),
        unread,
        messages: vec![
            ChatData {
                text: format!("{topic}?"),
                is_outgoing: false,
            },
            ChatData {
                text: format!("Sure, {topic}"),
                is_outgoing: true,
            },
            ChatData {
                text: "Got it, thanks!".into(),
                is_outgoing: false,
            },
            ChatData {
                text: format!("{topic} (4)"),
                is_outgoing: true,
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::{mock_dialogs, AppState};

    #[test]
    fn state_starts_without_session() {
        let state = AppState::default();
        assert!(state.session.is_none());
    }

    #[test]
    fn mock_data_has_both_message_directions() {
        let dialogs = mock_dialogs();
        assert_eq!(dialogs.len(), 5);
        assert_eq!(dialogs[0].title, "Saved Messages");
        assert_eq!(dialogs[4].title, "News");
        assert!(dialogs.iter().all(|d| d.messages.len() == 4));
        assert!(dialogs
            .iter()
            .all(|d| d.messages.iter().any(|m| m.is_outgoing)));
        assert!(dialogs
            .iter()
            .all(|d| d.messages.iter().any(|m| !m.is_outgoing)));
    }
}
