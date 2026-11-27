//! Application layer: owns the UI event loop and drives login steps in tokio.
//! The UI never calls grammers; it only exchanges channel messages.

use std::path::Path;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use anyhow::{Context as _, Result};
use slint::{ComponentHandle as _, Timer, TimerMode};
use tokio::sync::RwLock;

mod requests;

use crate::tg::auth::resolve_session_path;
use crate::tg::updates::{self, LiveEvent, RECONNECT_DELAY};
use crate::tg::{AuthSession, AuthStep, Client, DialogInfo, MessageInfo, PeerId};
use crate::ui::{self, AppEvent, AppWindow, UserAction};

/// How many conversations and messages to load per request.
const DIALOG_LIMIT: usize = 50;
const HISTORY_LIMIT: usize = 50;
/// Maximum live events processed per loop iteration (keeps clicks responsive).
const LIVE_BATCH: usize = 64;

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
    /// Peer of the open chat; survives dialog-list reordering.
    selected_peer: Option<PeerId>,
    /// Messages shown in the open chat, appended to by live updates.
    messages: Vec<MessageInfo>,
    /// The live update task is only spawned once per session.
    updates_started: bool,
}

impl AppState {
    /// Keep an authorized (or in-progress) session alive for later requests.
    fn remember(&mut self, session: Arc<AuthSession>) {
        self.session = Some(session);
    }

    /// Clone the session handle, releasing the state lock immediately.
    fn session(&self) -> Option<Arc<AuthSession>> {
        self.session.clone()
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

    /// Currently open dialog row.
    fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Peer of the currently open chat.
    fn selected_peer(&self) -> Option<PeerId> {
        self.selected_peer
    }

    /// Cached messages of the open chat.
    fn messages(&self) -> &[MessageInfo] {
        &self.messages
    }

    /// Record the chat that was just opened and its loaded history.
    fn set_open(&mut self, index: usize, peer: PeerId, messages: Vec<MessageInfo>) {
        self.selected = Some(index);
        self.selected_peer = Some(peer);
        self.messages = messages;
    }

    /// Append one live message to the open chat's cache.
    fn push_message(&mut self, message: MessageInfo) {
        self.messages.push(message);
    }

    /// Resolve the open chat again after a dialog-list refresh.
    fn reselect(&mut self, dialogs: &[DialogInfo]) {
        self.selected = self
            .selected_peer
            .and_then(|peer| dialogs.iter().position(|d| d.peer.id == peer));
    }

    /// Mark the live stream as started; returns `false` if already started.
    fn mark_updates_started(&mut self) -> bool {
        if self.updates_started {
            return false;
        }
        self.updates_started = true;
        true
    }

}

/// Create the window, start the 50 ms polling timer, and drive login steps
/// from a tokio task. The Slint event loop must stay on the main thread.
pub async fn run(api_id: i32, api_hash: &str) -> Result<()> {
    let (action_tx, action_rx) = mpsc::channel::<UserAction>();
    let (event_tx, event_rx) = mpsc::channel::<AppEvent>();
    let (live_tx, live_rx) = mpsc::channel::<LiveEvent>();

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
            live_rx,
            live_tx,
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
    session_path: &Path,
    actions: mpsc::Receiver<UserAction>,
    live: mpsc::Receiver<LiveEvent>,
    live_tx: mpsc::Sender<LiveEvent>,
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
        Some(AuthStep::LoggedIn) => {
            requests::show_dialogs(&state, &events).await;
            spawn_updates_once(api_id, api_hash, session_path, &state, live_tx.clone()).await;
        }
        _ => {
            let _ = events.send(AppEvent::Status("Enter your phone number".into()));
        }
    }

    loop {
        // UI actions win over live traffic: a click must never queue behind a
        // burst of updates. Only one action is handled per iteration.
        let action = match actions.try_recv() {
            Ok(action) => Some(action),
            Err(mpsc::TryRecvError::Disconnected) => break,
            Err(mpsc::TryRecvError::Empty) => None,
        };
        let had_action = action.is_some();

        if let Some(action) = action {
            match action {
                UserAction::SubmitPhone(phone) => {
                    let _ = events.send(AppEvent::Status("Requesting code...".into()));
                    report(
                        auth.submit_phone(&phone).await,
                        &events,
                        &state,
                        api_id,
                        api_hash,
                        session_path,
                        &live_tx,
                    )
                    .await;
                }
                UserAction::SubmitCode(code) => {
                    let _ = events.send(AppEvent::Status("Checking code...".into()));
                    report(
                        auth.submit_code(&code).await,
                        &events,
                        &state,
                        api_id,
                        api_hash,
                        session_path,
                        &live_tx,
                    )
                    .await;
                }
                UserAction::SubmitPassword(password) => {
                    let _ = events.send(AppEvent::Status("Checking password...".into()));
                    report(
                        auth.submit_password(&password).await,
                        &events,
                        &state,
                        api_id,
                        api_hash,
                        session_path,
                        &live_tx,
                    )
                    .await;
                }
                UserAction::BackToPhone => {
                    let _ = events.send(AppEvent::Screen(0));
                    let _ = events.send(AppEvent::Status("Enter your phone number".into()));
                }
                UserAction::PickDialog(index) => {
                    requests::load_history(index, &state, &events).await;
                }
                UserAction::SendText(text) => {
                    let index = state.read().await.selected();
                    requests::send_text(index, &text, &state, &events).await;
                }
            }
        }

        // Live events only touch the in-memory cache now (no RPC). Bound the
        // batch so the loop always comes back to the action channel.
        for _ in 0..LIVE_BATCH {
            match live.try_recv() {
                Ok(LiveEvent::NewMessage { peer, message }) => {
                    requests::handle_live_message(peer, message, &state, &events).await;
                }
                // Edited/deleted updates carry no fields we cache. Never
                // refetch dialogs here: that caused the request spam.
                Ok(LiveEvent::DialogsChanged) => {}
                Ok(LiveEvent::StreamFailed(err)) => {
                    status_error(format!("updates: {err}"), &events);
                }
                Err(_) => break,
            }
        }

        if !had_action {
            tokio::time::sleep(Duration::from_millis(10)).await;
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
    api_id: i32,
    api_hash: &str,
    session_path: &Path,
    live: &mpsc::Sender<LiveEvent>,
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
            AuthStep::LoggedIn => {
                requests::show_dialogs(state, events).await;
                spawn_updates_once(api_id, api_hash, session_path, state, live.clone()).await;
            }
        },
        Err(err) => status_error(err, events),
    }
}

/// Start the live update task once, after dialogs have cached the peers.
async fn spawn_updates_once(
    api_id: i32,
    api_hash: &str,
    session_path: &Path,
    state: &Arc<RwLock<AppState>>,
    live: mpsc::Sender<LiveEvent>,
) {
    if !state.write().await.mark_updates_started() {
        return;
    }
    let task_state = Arc::clone(state);
    let api_hash = api_hash.to_owned();
    let session_path = session_path.to_path_buf();
    tokio::spawn(async move {
        updates_loop(api_id, &api_hash, &session_path, task_state, live).await;
    });
}

/// Run the stream, then reconnect with a fixed backoff whenever it fails.
async fn updates_loop(
    api_id: i32,
    api_hash: &str,
    session_path: &Path,
    state: Arc<RwLock<AppState>>,
    live: mpsc::Sender<LiveEvent>,
) {
    loop {
        // Take the state lock only to clone the Arc. `take_updates()` is a
        // separate await: never hold the RwLock guard across it, or a writer
        // (history load, reconnect) can be starved indefinitely.
        let session = state.read().await.session();
        let pair = match session {
            Some(session) => {
                let client = session.client();
                session.take_updates().await.map(|receiver| (client, receiver))
            }
            None => None,
        };

        match pair {
            Some((client, receiver)) => {
                if let Err(err) = updates::stream_once(client, receiver, &live).await {
                    let _ = live.send(LiveEvent::StreamFailed(err.to_string()));
                    reconnect_session(api_id, api_hash, session_path, &state).await;
                    tokio::time::sleep(RECONNECT_DELAY).await;
                }
            }
            None => {
                reconnect_session(api_id, api_hash, session_path, &state).await;
                tokio::time::sleep(RECONNECT_DELAY).await;
            }
        }
    }
}

/// Rebuild the sender pool so the update stream gets a fresh receiver.
async fn reconnect_session(
    api_id: i32,
    api_hash: &str,
    session_path: &Path,
    state: &Arc<RwLock<AppState>>,
) {
    match AuthSession::connect(api_id, api_hash, session_path).await {
        Ok(auth) => state.write().await.remember(Arc::new(auth)),
        Err(err) => tracing::warn!(error = %err, "update stream reconnect failed"),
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
        assert!(!state.updates_started);
        assert!(state.session().is_none());
    }

    #[test]
    fn update_task_starts_only_once() {
        let mut state = AppState::default();
        assert!(state.mark_updates_started());
        assert!(!state.mark_updates_started());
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
