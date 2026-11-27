//! Request orchestration between UI actions and the protocol layer.
//!
//! Runs on the tokio worker: network calls happen here, results are pushed to
//! the UI as [`AppEvent`] snapshots, and failures stay in the status bar.

use std::sync::{mpsc, Arc};

use tokio::sync::RwLock;

use crate::tg::client::{get_history, list_dialogs, send_text as tg_send_text};
use crate::tg::{MessageInfo, PeerId};
use crate::ui::AppEvent;

use super::{status_error, AppState, Folder, DIALOG_LIMIT, HISTORY_LIMIT};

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
            // One copy for the cache, one owned copy for the UI channel.
            let visible = {
                let mut guard = state.write().await;
                guard.set_dialogs(dialogs);
                guard.resolve_visible_selected();
                let selected = guard.selected();
                let visible = guard.visible_dialogs();
                (visible, selected)
            };
            let _ = events.send(AppEvent::Dialogs(visible.0));
            if let Some(index) = visible.1 {
                let _ = events.send(AppEvent::Selected(index as i32));
            }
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
            // Cache and channel each own their snapshot; no shared pointer needed.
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

/// Apply a live message to the in-memory dialog cache and emit a UI delta.
///
/// There is deliberately no `list_dialogs()` here: one RPC per incoming
/// message was the source of the request spam and the click latency.
pub(super) async fn handle_live_message(
    peer: PeerId,
    message: MessageInfo,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let delta = {
        let mut guard = state.write().await;
        guard.apply_live_message(peer, &message)
    };
    let Some(delta) = delta else {
        // Unknown peer: not in the cached dialog list yet. Wait for the next
        // explicit dialog load rather than hammering the server.
        return;
    };

    if delta.open_chat {
        if let Some(index) = delta.from {
            // The cache keeps the message; the UI channel takes the owned copy.
            let _ = events.send(AppEvent::AppendMessage { index, message });
        }
    }
    if let (Some(from), Some(to)) = (delta.from, delta.to) {
        let _ = events.send(AppEvent::DialogMoved {
            from,
            to,
            preview: delta.preview,
            unread: delta.unread,
        });
    }
    if delta.selected_changed {
        let index = delta.selected.map_or(-1, |index| index as i32);
        let _ = events.send(AppEvent::Selected(index));
    }
}

/// Switch folders and repaint the sidebar from the cached dialog list.
pub(super) async fn select_folder(
    folder: Folder,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let (visible, selected, messages) = {
        let mut guard = state.write().await;
        guard.set_folder(folder);
        guard.resolve_visible_selected();
        (
            guard.visible_dialogs(),
            guard.selected(),
            guard.messages().to_vec(),
        )
    };

    let _ = events.send(AppEvent::Dialogs(visible));
    let _ = events.send(AppEvent::Status(folder.label().into()));
    match selected {
        Some(index) => {
            let _ = events.send(AppEvent::Selected(index as i32));
            if !messages.is_empty() {
                let _ = events.send(AppEvent::History { index, messages });
            }
        }
        None => {
            let _ = events.send(AppEvent::Selected(-1));
            state.write().await.close_chat();
        }
    }
}
