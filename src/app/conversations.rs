//! Resolve message and conversation menu targets against the current cache.

use tokio::sync::{mpsc::UnboundedSender, RwLock};

use crate::tg::client::chat_key;
use crate::tg::{actions, DialogInfo};
use crate::ui::{AppEvent, DialogCommand};

use super::{status_error, AppState};

pub(super) fn open_chat_matches(state: &AppState, key: &str) -> bool {
    state
        .selected_peer
        .is_some_and(|peer| chat_key(peer) == key)
}

pub(super) fn deletable(state: &AppState, chat: &str, id: i32) -> bool {
    id > 0
        && open_chat_matches(state, chat)
        && state
            .messages()
            .iter()
            .any(|message| message.id == id && message.is_outgoing)
}

pub(super) fn forward_targets(state: &AppState, chat: &str, id: i32) -> Vec<(String, String)> {
    if !open_chat_matches(state, chat)
        || id <= 0
        || !state.messages().iter().any(|message| message.id == id)
    {
        return Vec::new();
    }
    state
        .dialogs
        .iter()
        .map(|dialog| (chat_key(dialog.peer.id), dialog.title.clone()))
        .collect()
}

fn dialog_by_key<'a>(state: &'a AppState, key: &str) -> Option<&'a DialogInfo> {
    state
        .dialogs
        .iter()
        .find(|dialog| chat_key(dialog.peer.id) == key)
}

pub(super) async fn forward(
    chat: &str,
    id: i32,
    destination: &str,
    state: &RwLock<AppState>,
    events: &UnboundedSender<AppEvent>,
) {
    let request = {
        let guard = state.read().await;
        if !open_chat_matches(&guard, chat)
            || id <= 0
            || !guard.messages().iter().any(|message| message.id == id)
        {
            return;
        }
        guard
            .client()
            .zip(dialog_by_key(&guard, chat).zip(dialog_by_key(&guard, destination)))
            .map(|(client, (source, target))| (client, source.peer, target.peer))
    };
    let Some((client, source, target)) = request else {
        return;
    };
    match actions::forward_message(&client, source, target, id).await {
        Ok(message) => {
            if let Some(message) = message {
                let mut guard = state.write().await;
                if let Some((delta, change)) = guard.apply_message(target.id, &message) {
                    super::requests::emit_message_change(
                        events,
                        delta.from.unwrap_or(0),
                        delta,
                        change,
                    );
                }
            }
            let _ = events.send(AppEvent::Status("Message forwarded".into()));
        }
        Err(err) => status_error(err, events),
    }
}

pub(super) async fn change(
    key: &str,
    action: DialogCommand,
    state: &RwLock<AppState>,
    events: &UnboundedSender<AppEvent>,
) {
    let request = {
        let guard = state.read().await;
        guard
            .client()
            .zip(dialog_by_key(&guard, key))
            .map(|(client, dialog)| {
                (
                    client,
                    dialog.peer,
                    guard.custom_folder().map(|folder| folder.id),
                    dialog.kind,
                )
            })
    };
    let Some((client, peer, folder, kind)) = request else {
        return;
    };
    if let (DialogCommand::Pin(pin), Some(folder)) = (action, folder) {
        let own_chat = kind == crate::tg::client::DialogKind::Saved;
        match crate::tg::client::pin_in_folder(&client, folder, peer, pin, own_chat).await {
            Ok(folders) => {
                let mut guard = state.write().await;
                guard.set_folders(folders.clone());
                let _ = events.send(AppEvent::Folders(folders));
                refresh_dialogs(&mut guard, events);
            }
            Err(err) => status_error(err, events),
        }
        return;
    }
    let result = match action {
        DialogCommand::Read => actions::mark_as_read(&client, &peer).await,
        DialogCommand::Archive(archive) => actions::archive_dialog(&client, peer, archive).await,
        DialogCommand::Pin(pin) => actions::pin_dialog(&client, peer, pin).await,
    };
    if let Err(err) = result {
        status_error(err, events);
        return;
    }
    let mut guard = state.write().await;
    let Some(index) = guard
        .dialogs
        .iter()
        .position(|dialog| dialog.peer.id == peer.id)
    else {
        return;
    };
    match action {
        DialogCommand::Read => {
            let index = guard
                .visible_dialogs()
                .position(|dialog| dialog.peer.id == peer.id);
            super::organization::clear_unread(&mut guard, peer.id, index, events);
            return;
        }
        DialogCommand::Archive(archive) => {
            guard.dialogs[index].is_archived = archive;
            guard.unread_dirty = true;
        }
        DialogCommand::Pin(pin) => {
            let mut dialog = guard.dialogs.remove(index);
            dialog.is_pinned = pin;
            let position = if pin {
                0
            } else {
                guard.dialogs.iter().take_while(|row| row.is_pinned).count()
            };
            guard.dialogs.insert(position, dialog);
        }
    }
    refresh_dialogs(&mut guard, events);
}

fn refresh_dialogs(state: &mut AppState, events: &UnboundedSender<AppEvent>) {
    state.resolve_visible_selected();
    if state.selected().is_none() && state.selected_peer.is_some() {
        state.close_chat();
    }
    let _ = events.send(AppEvent::Dialogs(state.dialog_snapshot()));
    let _ = events.send(AppEvent::Selected(
        state.selected().map_or(-1, |index| index as i32),
    ));
}

#[cfg(test)]
mod tests {
    use super::{deletable, AppState};
    use crate::tg::{client::optimistic_message, PeerId};

    #[test]
    fn deletion_requires_own_confirmed_message_in_the_named_chat() {
        let alice = PeerId::user(1).unwrap();
        let bob = PeerId::user(2).unwrap();
        let mut own = optimistic_message("own", 9);
        own.id = 42;
        let mut other = optimistic_message("incoming", 10);
        other.id = 43;
        other.is_outgoing = false;
        let pending = optimistic_message("pending", 11);
        let mut state = AppState::default();
        state.set_open(0, alice, vec![own.clone(), other, pending.clone()]);

        assert!(deletable(&state, "1", 42));
        assert!(!deletable(&state, "1", 43));
        assert!(!deletable(&state, "1", pending.id));
        assert!(!deletable(&state, "2", 42));
        state.set_open(0, bob, vec![own]);
        assert!(!deletable(&state, "1", 42));
    }
}
