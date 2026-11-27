//! Request orchestration between UI actions and the protocol layer.
//!
//! Runs on the tokio worker: network calls happen here, results are pushed to
//! the UI as [`AppEvent`] snapshots, and failures stay in the status bar.

use std::path::PathBuf;
use std::sync::{mpsc, Arc};

use grammers_client::message::Message;
use tokio::sync::RwLock;

use crate::tg::actions;
use crate::tg::client::{
    get_history, get_profile, list_dialogs, list_folders, new_dialog_iter, optimistic_message,
    send_text as tg_send_text,
};
use crate::tg::search as tg_search;
use crate::tg::{downloader, Client, DialogInfo, FolderInfo, MessageInfo, PeerId};
use crate::ui::AppEvent;
use crate::utils::text_parser;

use super::{
    status_error, AppState, DialogDelta, MediaResult, MessageChange, ALL_FOLDER_ID, DIALOG_LIMIT,
    HISTORY_LIMIT,
};

/// Start one background media download; completion returns to the worker.
fn spawn_download(
    client: Client,
    message: Message,
    cache_dir: PathBuf,
    media: mpsc::Sender<MediaResult>,
    events: mpsc::Sender<AppEvent>,
) {
    tokio::spawn(async move {
        let msg_id = message.id();
        match downloader::download_media(&client, &message, &cache_dir).await {
            Ok(path) => {
                let _ = media.send(MediaResult {
                    msg_id,
                    path,
                    full: false,
                });
            }
            Err(err) => {
                tracing::warn!(error = %err, msg_id, "media download failed");
                let _ = events.send(AppEvent::Status(format!("Media download failed: {err}")));
                return;
            }
        }
        // The preview is visible now; fetch the high-resolution copy in the
        // background so opening the lightbox never waits for the network.
        if downloader::message_media_ref(&message)
            .is_some_and(|media| media.kind == crate::tg::MediaKind::Photo)
        {
            let full_client = client.clone();
            let full_events = events.clone();
            let full_media = media.clone();
            let full_dir = cache_dir.clone();
            tokio::spawn(async move {
                match downloader::download_full_photo(&full_client, &message, &full_dir).await {
                    Ok(path) => {
                        let _ = full_media.send(MediaResult {
                            msg_id,
                            path,
                            full: true,
                        });
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, msg_id, "full photo download failed");
                        let _ = full_events
                            .send(AppEvent::Status(format!("Full photo unavailable: {err}")));
                    }
                }
            });
        }
    });
}

/// Index loaded messages in a blocking task, off the UI and tokio workers.
async fn index_messages(state: &Arc<RwLock<AppState>>, messages: Vec<MessageInfo>) {
    let index = state.write().await.local_index();
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            for message in &messages {
                if let Err(err) = index.add(message) {
                    tracing::warn!(error = %err, "local indexing failed");
                }
            }
        })
        .await;
    });
}

/// Drop one message from the offline index after a server-side deletion.
async fn unindex_message(state: &Arc<RwLock<AppState>>, msg_id: i32) {
    let index = state.write().await.local_index();
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || index.remove(msg_id)).await;
    });
}

/// Switch to the dialog screen and load its real conversation list.
pub(super) async fn show_dialogs(state: &Arc<RwLock<AppState>>, events: &mpsc::Sender<AppEvent>) {
    let _ = events.send(AppEvent::Screen(3));
    let _ = events.send(AppEvent::Status("Loading dialogs...".into()));

    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };

    let mut iter = new_dialog_iter(&client, DIALOG_LIMIT);
    let (dialogs_result, folders_result) = tokio::join!(
        list_dialogs(&client, &mut iter, DIALOG_LIMIT),
        list_folders(&client)
    );
    let mut folders = vec![FolderInfo {
        id: ALL_FOLDER_ID,
        title: "All chats".into(),
        include_peers: Vec::new(),
        exclude_peers: Vec::new(),
        groups: false,
        broadcasts: false,
        exclude_archived: false,
    }];
    match folders_result {
        Ok(real) => folders.extend(real),
        Err(err) => tracing::warn!(error = %err, "chat filters unavailable"),
    }

    match dialogs_result {
        Ok(page) => {
            let count = page.dialogs.len();
            let exhausted = page.exhausted;
            // One copy for the cache, one owned copy for the UI channel.
            let visible = {
                let mut guard = state.write().await;
                guard.set_dialogs(page.dialogs);
                guard.set_dialog_iter(iter);
                guard.dialogs_exhausted = exhausted;
                guard.set_folders(folders.clone());
                guard.resolve_visible_selected();
                let selected = guard.selected();
                let visible = guard.visible_dialogs();
                (visible, selected)
            };
            let _ = events.send(AppEvent::Folders(folders));
            let _ = events.send(AppEvent::Dialogs(visible.0));
            if let Some(index) = visible.1 {
                let _ = events.send(AppEvent::Selected(index as i32));
            }
            let suffix = if exhausted { "" } else { " (scroll for more)" };
            let _ = events.send(AppEvent::Status(format!("Loaded {count} dialogs{suffix}")));
        }
        Err(err) => status_error(err, events),
    }
}

/// Fetch the next page of dialogs when the sidebar is scrolled to the bottom.
pub(super) async fn load_more_dialogs(
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let (iter, client) = {
        let mut guard = state.write().await;
        if guard.dialogs_loading || guard.dialogs_exhausted {
            return;
        }
        guard.dialogs_loading = true;
        (guard.take_dialog_iter(), guard.client())
    };
    let Some(mut iter) = iter else {
        state.write().await.dialogs_loading = false;
        return;
    };
    let Some(client) = client else {
        state.write().await.put_dialog_iter(iter, false);
        return;
    };

    match list_dialogs(&client, &mut iter, DIALOG_LIMIT).await {
        Ok(page) => {
            let added = {
                let mut guard = state.write().await;
                guard.put_dialog_iter(iter, page.exhausted);
                guard.merge_dialogs(page.dialogs)
            };
            let total = state.read().await.dialogs.len();
            if !added.is_empty() {
                let _ = events.send(AppEvent::DialogsAppend(added));
            }
            let suffix = if state.read().await.dialogs_exhausted {
                ""
            } else {
                " (scroll for more)"
            };
            let _ = events.send(AppEvent::Status(format!("Loaded {total} dialogs{suffix}")));
        }
        Err(err) => {
            state.write().await.put_dialog_iter(iter, false);
            status_error(err, events);
        }
    }
}

/// Load history for the clicked dialog and attach it to the sidebar row.
pub(super) async fn load_history(
    index: usize,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
    media: &mpsc::Sender<MediaResult>,
) {
    let Some(dialog) = state.read().await.dialog(index).cloned() else {
        return;
    };
    // A previous chat's feed must never be appended to by the next load.
    state.write().await.clear_messages();
    let _ = events.send(AppEvent::ChatSearchClear);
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
        Ok(history) => {
            let count = history.messages.len();
            // Cache and channel each own their snapshot; no shared pointer needed.
            {
                let mut guard = state.write().await;
                guard.set_open(index, dialog.peer.id, history.messages.clone());
                guard.remember_local(history.messages.iter());
            }
            index_messages(state, history.messages.clone()).await;
            let _ = events.send(AppEvent::Selected(index as i32));
            let _ = events.send(AppEvent::History {
                index,
                messages: history.messages,
                unread: dialog.unread_count,
            });
            if let Some(cache_dir) = downloader::media_cache_dir() {
                for message in history.downloads {
                    spawn_download(
                        client.clone(),
                        message,
                        cache_dir.clone(),
                        media.clone(),
                        events.clone(),
                    );
                }
            }
            let _ = events.send(AppEvent::Status(format!("Loaded {count} messages")));
        }
        Err(err) => status_error(err, events),
    }
}

/// Translate a cached message change into the smallest set of UI events.
fn emit_message_change(
    events: &mpsc::Sender<AppEvent>,
    index: usize,
    delta: DialogDelta,
    change: MessageChange,
) {
    if delta.open_chat && delta.from.is_some() {
        match change {
            MessageChange::Append(message) => {
                let _ = events.send(AppEvent::AppendMessage { index, message });
            }
            MessageChange::Replace { row, message } => {
                let _ = events.send(AppEvent::ReplaceMessage {
                    index,
                    row,
                    message,
                });
            }
            MessageChange::None => {}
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

/// Send, reply to, or edit the message submitted from the composer.
///
/// The optimistic bubble is matched to its server copy by `random_id`, so no
/// history refetch is needed on success.
pub(super) async fn send_text(
    index: Option<usize>,
    text: &str,
    reply_to: Option<i32>,
    edit_id: Option<i32>,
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
    let Some((peer_ref, peer, read_outbox_max_id)) = state
        .read()
        .await
        .dialog(index)
        .map(|dialog| (dialog.peer, dialog.peer.id, dialog.read_outbox_max_id))
    else {
        status_error("selected chat is unavailable", events);
        return;
    };
    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };

    if let Some(msg_id) = edit_id {
        let _ = events.send(AppEvent::Status("Editing...".into()));
        match actions::edit_message(&client, &peer_ref, msg_id, body).await {
            Ok(()) => {
                let rich_text = text_parser::format_markdown(body, &[]);
                if let Some((row, message)) =
                    state
                        .write()
                        .await
                        .edit_cached(peer, msg_id, body.into(), rich_text)
                {
                    let _ = events.send(AppEvent::ReplaceMessage {
                        index,
                        row,
                        message: message.clone(),
                    });
                    unindex_message(state, msg_id).await;
                    state
                        .write()
                        .await
                        .remember_local(std::iter::once(&message));
                    index_messages(state, vec![message]).await;
                }
                let _ = events.send(AppEvent::Status("Message edited".into()));
                let _ = events.send(AppEvent::ComposerModeClear);
            }
            Err(err) => status_error(err, events),
        }
        return;
    }

    let _ = events.send(AppEvent::Status("Sending...".into()));
    let random_id = rand::random::<i64>();
    let optimistic = optimistic_message(body, random_id);
    if let Some((delta, change)) = state.write().await.apply_message(peer, &optimistic) {
        emit_message_change(events, index, delta, change);
    }

    let result = match reply_to {
        Some(target) => actions::send_reply(&client, &peer_ref, body, target).await,
        None => tg_send_text(&client, &peer_ref, body, read_outbox_max_id).await,
    };
    match result {
        Ok(mut accepted) => {
            accepted.random_id = random_id;
            if let Some((delta, change)) = state.write().await.apply_message(peer, &accepted) {
                emit_message_change(events, index, delta, change);
            }
            state
                .write()
                .await
                .remember_local(std::iter::once(&accepted));
            index_messages(state, vec![accepted]).await;
            let _ = events.send(AppEvent::Status("Message sent".into()));
            let _ = events.send(AppEvent::ComposerModeClear);
        }
        Err(err) => {
            let messages = {
                let mut guard = state.write().await;
                guard.remove_message(peer, random_id);
                guard.messages().to_vec()
            };
            let _ = events.send(AppEvent::History {
                index,
                messages,
                unread: 0,
            });
            status_error(err, events);
        }
    }
}

/// Pick a local file with the native dialog and upload it to the open chat.
pub(super) async fn pick_attachment(
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let selected = {
        let guard = state.read().await;
        guard.selected().and_then(|index| {
            guard
                .dialog(index)
                .cloned()
                .map(|dialog| (index, dialog.peer, dialog.peer.id))
        })
    };
    let Some((index, peer_ref, peer)) = selected else {
        status_error("select a chat before attaching a file", events);
        return;
    };
    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };
    // File dialogs block: keep them off both the UI thread and the tokio worker.
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
            .add_filter("Documents", &["pdf", "txt", "doc", "docx"])
            .pick_file()
    })
    .await;
    let Some(path) = picked.ok().flatten() else {
        return;
    };
    let _ = events.send(AppEvent::Status("Uploading...".into()));
    match actions::send_file(&client, &peer_ref, &path).await {
        Ok(message) => {
            if let Some((delta, change)) = state.write().await.apply_message(peer, &message) {
                emit_message_change(events, index, delta, change);
            }
            let _ = events.send(AppEvent::Status("Attachment sent".into()));
        }
        Err(err) => status_error(err, events),
    }
}

/// Copy a message's text to the system clipboard without touching the UI thread.
pub(super) fn copy_message(
    msg_id: i32,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let Some(text) = state
        .try_read()
        .ok()
        .and_then(|guard| {
            guard
                .messages()
                .iter()
                .find(|message| message.id == msg_id)
                .map(|message| message.text.clone())
        })
        .filter(|text| !text.is_empty())
    else {
        let _ = events.send(AppEvent::Status("Nothing to copy".into()));
        return;
    };
    let clipboard_events = events.clone();
    tokio::spawn(async move {
        match tokio::task::spawn_blocking(move || {
            let mut clipboard = arboard::Clipboard::new()?;
            clipboard.set_text(text)
        })
        .await
        {
            Ok(Ok(())) => {
                let _ = clipboard_events.send(AppEvent::Status("Copied".into()));
            }
            Ok(Err(err)) => {
                let _ = clipboard_events.send(AppEvent::Status(format!("Clipboard error: {err}")));
            }
            Err(err) => {
                let _ = clipboard_events.send(AppEvent::Status(format!("Clipboard error: {err}")));
            }
        }
    });
}

/// Show the reply banner for one cached message.
pub(super) fn reply_message(
    msg_id: i32,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let Some(preview) = state.try_read().ok().and_then(|guard| {
        guard
            .messages()
            .iter()
            .find(|message| message.id == msg_id)
            .map(|message| {
                message
                    .text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(40)
                    .collect::<String>()
            })
    }) else {
        return;
    };
    let _ = events.send(AppEvent::ReplyTo { msg_id, preview });
}

/// Load an outgoing message's text into the composer for editing.
pub(super) fn begin_edit(
    msg_id: i32,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let Some(text) = state.try_read().ok().and_then(|guard| {
        guard
            .messages()
            .iter()
            .find(|message| message.id == msg_id && message.is_outgoing)
            .map(|message| message.text.clone())
    }) else {
        return;
    };
    let _ = events.send(AppEvent::EditDraft { msg_id, text });
}

/// Delete one accepted message on the server and from the local cache.
pub(super) async fn delete_message(
    msg_id: i32,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let selected = {
        let guard = state.read().await;
        guard.selected().and_then(|index| {
            guard.dialog(index).cloned().map(|dialog| {
                let peer = dialog.peer.id;
                (index, dialog.peer, peer)
            })
        })
    };
    let Some((index, peer_ref, peer)) = selected else {
        return;
    };
    let Some(client) = state.read().await.client() else {
        return;
    };
    let _ = events.send(AppEvent::Status("Deleting...".into()));
    match actions::delete_messages(&client, &peer_ref, &[msg_id]).await {
        Ok(()) => {
            let row = state.write().await.remove_message_by_id(peer, msg_id);
            if let Some(row) = row {
                let _ = events.send(AppEvent::DeleteMessage { index, row });
                unindex_message(state, msg_id).await;
            }
            let _ = events.send(AppEvent::Status("Message deleted".into()));
        }
        Err(err) => status_error(err, events),
    }
}

/// Mark the open chat as read when its feed was scrolled to the bottom.
pub(super) async fn mark_read(
    index: i32,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let index = match usize::try_from(index) {
        Ok(index) => index,
        Err(_) => return,
    };
    let peer = {
        let guard = state.read().await;
        guard
            .dialog(index)
            .map(|dialog| (dialog.peer, dialog.peer.id))
    };
    let Some((peer_ref, peer_id)) = peer else {
        return;
    };
    let Some(client) = state.read().await.client() else {
        return;
    };
    match actions::mark_as_read(&client, &peer_ref).await {
        Ok(()) => {
            state.write().await.clear_unread(peer_id);
            let _ = events.send(AppEvent::UnreadCleared { index });
        }
        Err(err) => status_error(err, events),
    }
}

/// Load the account profile and show the settings screen.
pub(super) async fn show_settings(state: &Arc<RwLock<AppState>>, events: &mpsc::Sender<AppEvent>) {
    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };
    match get_profile(&client).await {
        Ok(profile) => {
            let _ = events.send(AppEvent::Profile {
                name: profile.name,
                username: profile.username,
                photo: profile.photo,
            });
            let _ = events.send(AppEvent::Screen(4));
        }
        Err(err) => status_error(err, events),
    }
}

/// Remove every cached media file without touching the session database.
pub(super) async fn clear_cache(events: &mpsc::Sender<AppEvent>) {
    let Some(dir) = downloader::media_cache_dir() else {
        status_error("no media cache directory", events);
        return;
    };
    let mut removed = 0;
    if let Ok(mut entries) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            if path.is_file() && tokio::fs::remove_file(&path).await.is_ok() {
                removed += 1;
            }
        }
    }
    let _ = events.send(AppEvent::Status(format!("Cleared {removed} cached files")));
}

/// Search all chats on the server and replace the sidebar with the results.
pub(super) async fn search_global(
    query: &str,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let query = query.trim();
    if query.len() < 2 {
        state
            .write()
            .await
            .set_search_results(String::new(), Vec::new());
        let _ = events.send(AppEvent::SearchCleared);
        return;
    }
    if state.read().await.search_query == query {
        return;
    }
    let Some(client) = state.read().await.client() else {
        return;
    };
    match tg_search::search_global(&client, query, 30).await {
        Ok(hits) => {
            state
                .write()
                .await
                .set_search_results(query.to_owned(), hits.clone());
            let _ = events.send(AppEvent::SearchResults(hits));
        }
        Err(err) => status_error(err, events),
    }
}

/// Open a chat found by global search, inserting it into the dialog cache.
pub(super) async fn pick_search_result(
    index: usize,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
    media: &mpsc::Sender<MediaResult>,
) {
    let Some(hit) = state.read().await.search_result(index).cloned() else {
        return;
    };
    let visible = {
        let mut guard = state.write().await;
        guard.set_folder_id(ALL_FOLDER_ID);
        guard.remember_dialog(DialogInfo {
            title: hit.title,
            unread_count: 0,
            preview: hit.preview,
            date: String::new(),
            peer: hit.peer,
            read_outbox_max_id: 0,
            photo: None,
            is_pinned: false,
            is_archived: false,
        });
        guard.visible_dialogs()
    };
    let target = visible
        .iter()
        .position(|dialog| dialog.peer.id == hit.peer.id);
    let _ = events.send(AppEvent::Dialogs(visible));
    let _ = events.send(AppEvent::SearchCleared);
    if let Some(index) = target {
        load_history(index, state, events, media).await;
    }
}

/// Search inside the open chat, newest matches first.
pub(super) async fn local_search(
    query: &str,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let query = query.trim();
    if query.is_empty() {
        let _ = events.send(AppEvent::ChatSearchClear);
        return;
    }
    let selected = {
        let guard = state.read().await;
        guard
            .selected()
            .and_then(|index| guard.dialog(index))
            .map(|dialog| dialog.peer)
    };
    let Some(peer) = selected else {
        return;
    };

    // Offline index first: instant results for everything already downloaded.
    let (index, cached) = {
        let mut guard = state.write().await;
        (guard.local_index(), guard.local_messages().to_vec())
    };
    if !cached.is_empty() {
        let indexed_query = query.to_owned();
        let found = tokio::task::spawn_blocking(move || index.search(&indexed_query, 50)).await;
        if let Ok(Ok(ids)) = found {
            if !ids.is_empty() {
                let results = ids
                    .into_iter()
                    .filter_map(|id| cached.iter().find(|message| message.id == id).cloned())
                    .collect::<Vec<_>>();
                if !results.is_empty() {
                    let _ = events.send(AppEvent::ChatSearch(results));
                    return;
                }
            }
        }
    }

    let Some(client) = state.read().await.client() else {
        return;
    };
    match tg_search::search_in_chat(&client, peer, query, 50).await {
        Ok(messages) => {
            let _ = events.send(AppEvent::ChatSearch(messages));
        }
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
    download: Option<Box<Message>>,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
    media: &mpsc::Sender<MediaResult>,
) {
    let result = state.write().await.apply_message(peer, &message);
    let Some((delta, change)) = result else {
        // Unknown peer: wait for the next explicit dialog load.
        return;
    };
    let index = delta.from.unwrap_or(0);
    let indexing = match &change {
        MessageChange::Append(snapshot) => Some((snapshot.clone(), false)),
        MessageChange::Replace { message, .. } => Some((message.clone(), true)),
        MessageChange::None => None,
    };
    emit_message_change(events, index, delta, change);
    if let Some((snapshot, replacing)) = indexing {
        if replacing {
            unindex_message(state, snapshot.id).await;
        }
        state
            .write()
            .await
            .remember_local(std::iter::once(&snapshot));
        index_messages(state, vec![snapshot]).await;
    }

    if let (Some(message), Some(cache_dir)) =
        (download.map(|boxed| *boxed), downloader::media_cache_dir())
    {
        let client = state.read().await.client();
        if let Some(client) = client {
            spawn_download(client, message, cache_dir, media.clone(), events.clone());
        }
    }
}

/// Switch folders and repaint the sidebar from the cached dialog list.
pub(super) async fn select_folder(
    folder: i32,
    state: &Arc<RwLock<AppState>>,
    events: &mpsc::Sender<AppEvent>,
) {
    let (visible, selected, messages, unread, title) = {
        let mut guard = state.write().await;
        guard.set_folder_id(folder);
        guard.resolve_visible_selected();
        let unread = guard
            .selected()
            .and_then(|index| guard.dialog(index))
            .map_or(0, |dialog| dialog.unread_count);
        (
            guard.visible_dialogs(),
            guard.selected(),
            guard.messages().to_vec(),
            unread,
            guard.folder_title(),
        )
    };

    let _ = events.send(AppEvent::Dialogs(visible));
    let _ = events.send(AppEvent::Status(title));
    match selected {
        Some(index) => {
            let _ = events.send(AppEvent::Selected(index as i32));
            if !messages.is_empty() {
                let _ = events.send(AppEvent::History {
                    index,
                    messages,
                    unread,
                });
            }
        }
        None => {
            let _ = events.send(AppEvent::Selected(-1));
            state.write().await.close_chat();
        }
    }
}
