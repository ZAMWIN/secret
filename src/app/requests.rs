//! Request orchestration between UI actions and the protocol layer.
//!
//! Runs on the tokio worker: network calls happen here, results are pushed to
//! the UI as [`AppEvent`] snapshots, and failures stay in the status bar.

use std::sync::{mpsc, Arc};

use tokio::sync::RwLock;

use crate::tg::client::{get_history, list_dialogs, send_text as tg_send_text};
use crate::tg::{MessageInfo, PeerId};
use crate::ui::AppEvent;

use super::{status_error, AppState, DIALOG_LIMIT, HISTORY_LIMIT};

/// Switch to the dialog screen and load its real conversation list.
pub(super) async fn show_dialogs(state: &Arc<RwLock<AppState>>, events: &mpsc::Sender<AppEvent>) {
    let _ = events.send(AppEvent::Screen(3));
    let _ = events.send(AppEvent::Status("Loading dialogs...".into()));

    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };

    match list_dialogs(&client, DIALOG_LIMIT).await {
        Ok(dialogs) => {
            let count = dialogs.len();
            state.write().await.set_dialogs(dialogs.clone());
            let _ = events.send(AppEvent::Dialogs(dialogs));
            let _ = events.send(AppEvent::Status(format!("Loaded {count} dialogs")));
        }
        Err(err) => status_error(err, events),
    }
}

/// Load history for the clicked dialog and attach it to the sidebar row.
pub(super) async fn load_history(
    index: usize,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let Some(dialog) = state.read().await.dialog(index).cloned() else {
        return;
    };
    let _ = events.send(AppEvent::Status("Loading history...".into()));

    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };

    match get_history(
        &client,
        &dialog.peer,
        dialog.read_outbox_max_id,
        HISTORY_LIMIT,
    )
    .await
    {
        Ok(messages) => {
            let count = messages.len();
            state
                .write()
                .await
                .set_open(index, dialog.peer.id, messages.clone());
            let _ = events.send(AppEvent::Selected(index as i32));
            let _ = events.send(AppEvent::History { index, messages });
            let _ = events.send(AppEvent::Status(format!("Loaded {count} messages")));
        }
        Err(err) => status_error(err, events),
    }
}

/// Send the composer text to the open chat, then refresh its history.
///
/// The refresh is deliberately simple: an optimistic bubble keyed by
/// `random_id` belongs to the next stage. Here the accepted server message
/// simply reappears with the rest of the history.
pub(super) async fn send_text(
    index: Option<usize>,
    text: &str,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let _ = events.send(AppEvent::ClearDraft);

    let Some(index) = index else {
        status_error("select a chat before sending", events);
        return;
    };
    let body = text.trim();
    if body.is_empty() {
        return;
    }
    let Some(dialog) = state.read().await.dialog(index).cloned() else {
        status_error("selected chat is unavailable", events);
        return;
    };
    let _ = events.send(AppEvent::Status("Sending...".into()));

    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };

    match tg_send_text(&client, &dialog.peer, body).await {
        Ok(()) => load_history(index, state, events).await,
        Err(err) => status_error(err, events),
    }
}

/// Append a live message to the open chat; refresh the sidebar for other chats.
pub(super) async fn handle_live_message(
    peer: PeerId,
    message: MessageInfo,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let open_index = {
        let guard = state.read().await;
        guard
            .selected()
            .filter(|_| guard.selected_peer() == Some(peer))
    };

    if let Some(index) = open_index {
        state.write().await.push_message(message.clone());
        let _ = events.send(AppEvent::AppendMessage { index, message });
    } else {
        refresh_dialogs(state, events).await;
    }
}

/// Re-fetch dialogs without dropping the open chat's loaded message history.
pub(super) async fn refresh_dialogs(
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let Some(client) = state.read().await.client() else {
        return;
    };

    match list_dialogs(&client, DIALOG_LIMIT).await {
        Ok(dialogs) => {
            let (messages, index) = {
                let mut guard = state.write().await;
                guard.reselect(&dialogs);
                (guard.messages().to_vec(), guard.selected())
            };
            let _ = events.send(AppEvent::Dialogs(dialogs));
            if let Some(index) = index {
                let _ = events.send(AppEvent::Selected(index as i32));
                if !messages.is_empty() {
                    let _ = events.send(AppEvent::History { index, messages });
                }
            }
        }
        Err(err) => status_error(err, events),
    }
}
