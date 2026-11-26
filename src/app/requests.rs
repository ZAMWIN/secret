//! Request orchestration between UI actions and the protocol layer.
//!
//! Runs on the tokio worker: network calls happen here, results are pushed to
//! the UI as [`AppEvent`] snapshots, and failures stay in the status bar.

use std::sync::{mpsc, Arc};

use tokio::sync::RwLock;

use crate::tg::client::{get_history, list_dialogs};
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

    match get_history(&client, &dialog.peer, dialog.read_outbox_max_id, HISTORY_LIMIT).await {
        Ok(messages) => {
            let count = messages.len();
            let _ = events.send(AppEvent::Selected(index as i32));
            let _ = events.send(AppEvent::History { index, messages });
            let _ = events.send(AppEvent::Status(format!("Loaded {count} messages")));
        }
        Err(err) => status_error(err, events),
    }
}
