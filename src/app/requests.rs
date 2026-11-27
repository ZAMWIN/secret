//! Request orchestration between UI actions and the protocol layer.
//!
//! Runs on the tokio worker: network calls happen here, results are pushed to
//! the UI as [`AppEvent`] snapshots, and failures stay in the status bar.

use std::path::PathBuf;
use std::sync::Arc;

use grammers_client::message::Message;
use tokio::sync::{mpsc::UnboundedSender, RwLock};

use crate::tg::actions;
use crate::tg::client::{
    get_history, get_profile, list_dialogs, list_folders, new_dialog_iter, optimistic_message,
    send_text as tg_send_text,
};
use crate::tg::local_index::LocalIndex;
use crate::tg::search as tg_search;
use crate::tg::{downloader, Client, DialogInfo, FolderInfo, MessageInfo, PeerId};
use crate::ui::AppEvent;
use crate::utils::text_parser;

use super::{
    status_error, AppState, DialogDelta, MediaResult, MessageChange, ALL_FOLDER_ID, DIALOG_LIMIT,
    HISTORY_LIMIT,
};

/// Start one background media download; completion returns to the worker.
async fn queue_downloads(
    state: &Arc<RwLock<AppState>>,
    client: &Client,
    peer: PeerId,
    messages: impl IntoIterator<Item = Message>,
    media: &UnboundedSender<MediaResult>,
) {
    let Some(cache_dir) = downloader::media_cache_dir() else {
        return;
    };
    let mut state = state.write().await;
    if state.selected_peer != Some(peer) {
        return;
    }
    while state.media_tasks.try_join_next().is_some() {}
    for message in messages {
        let (client, cache_dir, media) = (client.clone(), cache_dir.clone(), media.clone());
        state
            .media_tasks
            .spawn(download_message(client, peer, message, cache_dir, media));
    }
}

async fn download_message(
    client: Client,
    peer: PeerId,
    message: Message,
    cache_dir: PathBuf,
    media: UnboundedSender<MediaResult>,
) {
    let msg_id = message.id();
    match downloader::download_media(&client, &message, &cache_dir).await {
        Ok(path) => {
            let _ = media.send(MediaResult {
                peer,
                msg_id,
                path,
                full: false,
            });
        }
        Err(err) => {
            tracing::debug!(error = %err, msg_id, "media download failed");
            return;
        }
    }
    // The preview is visible now; fetch the high-resolution copy in the
    // background so opening the lightbox never waits for the network.
    if downloader::message_media_ref(&message)
        .is_some_and(|media| media.kind == crate::tg::MediaKind::Photo)
    {
        match downloader::download_full_photo(&client, &message, &cache_dir).await {
            Ok(path) => {
                let _ = media.send(MediaResult {
                    peer,
                    msg_id,
                    path,
                    full: true,
                });
            }
            Err(err) => {
                tracing::debug!(error = %err, msg_id, "full photo download failed");
            }
        }
    }
}

/// Index loaded messages in a blocking task, off the UI and tokio workers.
async fn index_messages(state: &Arc<RwLock<AppState>>, peer: PeerId, messages: Vec<MessageInfo>) {
    if messages.is_empty() {
        return;
    }
    let existing = state.read().await.local_index.clone();
    let result = tokio::task::spawn_blocking(move || {
        let index = match existing {
            Some(index) => index,
            None => Arc::new(LocalIndex::new()?),
        };
        index.remember(peer, messages)?;
        Ok::<_, anyhow::Error>(index)
    })
    .await;
    match result {
        Ok(Ok(index)) => state.write().await.local_index = Some(index),
        Ok(Err(err)) => tracing::warn!(error = %err, "local indexing failed"),
        Err(err) => tracing::warn!(error = %err, "local indexing task failed"),
    }
}

/// Drop one message from the offline index after a server-side deletion.
async fn unindex_message(state: &Arc<RwLock<AppState>>, peer: PeerId, msg_id: i32) {
    let index = state.read().await.local_index.clone();
    if let Some(index) = index {
        match tokio::task::spawn_blocking(move || index.remove(peer, msg_id)).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(error = %err, "local index deletion failed"),
            Err(err) => tracing::warn!(error = %err, "local index deletion task failed"),
        }
    }
}

/// Switch to the dialog screen and load its real conversation list.
pub(super) async fn show_dialogs(
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) {
    let _ = events.send(AppEvent::Screen(3));
    let _ = events.send(AppEvent::Status("Loading dialogs...".into()));

    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return;
    };

    let mut iter = new_dialog_iter(&client);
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
                let visible = guard.visible_dialogs().cloned().collect();
                (visible, selected)
            };
            let _ = events.send(AppEvent::Folders(folders));
            let _ = events.send(AppEvent::Dialogs(visible.0));
            let _ = events.send(AppEvent::DialogsPageFinished(!exhausted));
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
    events: &UnboundedSender<AppEvent>,
) {
    let (iter, client) = {
        let mut guard = state.write().await;
        if guard.dialogs_loading || guard.dialogs_exhausted {
            let _ = events.send(AppEvent::DialogsPageFinished(!guard.dialogs_exhausted));
            return;
        }
        guard.dialogs_loading = true;
        (guard.take_dialog_iter(), guard.client())
    };
    let Some(mut iter) = iter else {
        state.write().await.dialogs_loading = false;
        let _ = events.send(AppEvent::DialogsPageFinished(false));
        return;
    };
    let Some(client) = client else {
        state.write().await.put_dialog_iter(iter, false);
        let _ = events.send(AppEvent::DialogsPageFinished(true));
        return;
    };

    match list_dialogs(&client, &mut iter, DIALOG_LIMIT).await {
        Ok(page) => {
            let exhausted = page.exhausted;
            let added = {
                let mut guard = state.write().await;
                guard.put_dialog_iter(iter, page.exhausted);
                guard.merge_dialogs(page.dialogs)
            };
            let total = state.read().await.dialogs.len();
            if !added.is_empty() {
                let _ = events.send(AppEvent::DialogsAppend(added));
            }
            let _ = events.send(AppEvent::DialogsPageFinished(!exhausted));
            let suffix = if exhausted {
                ""
            } else {
                " (scroll for more)"
            };
            let _ = events.send(AppEvent::Status(format!("Loaded {total} dialogs{suffix}")));
        }
        Err(err) => {
            state.write().await.put_dialog_iter(iter, false);
            let _ = events.send(AppEvent::DialogsPageFinished(true));
            status_error(err, events);
        }
    }
}

/// Load history for the clicked dialog and attach it to the sidebar row.
pub(super) async fn load_history(
    index: usize,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
    media: &UnboundedSender<MediaResult>,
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
                guard.media_tasks.abort_all();
                guard.set_open(index, dialog.peer.id, history.messages.clone());
            }
            let indexed = history.messages.clone();
            let _ = events.send(AppEvent::LightboxClose);
            let _ = events.send(AppEvent::Selected(index as i32));
            let _ = events.send(AppEvent::History {
                index,
                messages: history.messages,
                unread: dialog.unread_count,
            });
            queue_downloads(state, &client, dialog.peer.id, history.downloads, media).await;
            let _ = events.send(AppEvent::Status(format!("Loaded {count} messages")));
            index_messages(state, dialog.peer.id, indexed).await;
        }
        Err(err) => status_error(err, events),
    }
}

/// Translate a cached message change into the smallest set of UI events.
fn emit_message_change(
    events: &UnboundedSender<AppEvent>,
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
    events: &UnboundedSender<AppEvent>,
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
                let edited = state
                    .write()
                    .await
                    .edit_cached(peer, msg_id, body.into(), rich_text);
                if let Some((row, message)) = edited {
                    let _ = events.send(AppEvent::ReplaceMessage {
                        index,
                        row,
                        message: message.clone(),
                    });
                    index_messages(state, peer, vec![message]).await;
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
            index_messages(state, peer, vec![accepted]).await;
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
    events: &UnboundedSender<AppEvent>,
) {
    let selected = {
        let guard = state.read().await;
        guard.selected().and_then(|index| {
            guard
                .dialog(index)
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
pub(super) async fn copy_message(
    msg_id: i32,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) {
    let text = state
        .read()
        .await
        .messages()
        .iter()
        .find(|message| message.id == msg_id && !message.text.is_empty())
        .map(|message| message.text.clone());
    let Some(text) = text
    else {
        let _ = events.send(AppEvent::Status("Nothing to copy".into()));
        return;
    };
    copy_text(text, events).await;
}

pub(super) async fn copy_text(text: String, events: &UnboundedSender<AppEvent>) {
    let outcome = tokio::task::spawn_blocking(move || {
        let mut clipboard = arboard::Clipboard::new()?;
        clipboard.set_text(text)
    })
    .await;
    match outcome {
        Ok(Ok(())) => {
            let _ = events.send(AppEvent::Status("Copied".into()));
        }
        Ok(Err(err)) => status_error(format!("clipboard: {err}"), events),
        Err(err) => status_error(format!("clipboard task: {err}"), events),
    }
}

/// Show the reply banner for one cached message.
pub(super) fn reply_message(
    msg_id: i32,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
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
    events: &UnboundedSender<AppEvent>,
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
    events: &UnboundedSender<AppEvent>,
) {
    let selected = {
        let guard = state.read().await;
        guard.selected().and_then(|index| {
            guard.dialog(index).map(|dialog| {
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
                unindex_message(state, peer, msg_id).await;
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
    events: &UnboundedSender<AppEvent>,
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
pub(super) async fn show_settings(
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) {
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
pub(super) async fn clear_cache(events: &UnboundedSender<AppEvent>) {
    match downloader::clear_media_cache().await {
        Ok(removed) => {
            let _ = events.send(AppEvent::Status(format!("Cleared {removed} cached files")));
        }
        Err(err) => status_error(err, events),
    }
}

/// Search all chats on the server and replace the sidebar with the results.
pub(super) async fn search_global(
    query: &str,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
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
    events: &UnboundedSender<AppEvent>,
    media: &UnboundedSender<MediaResult>,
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
        guard.visible_dialogs().cloned().collect::<Vec<_>>()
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
    events: &UnboundedSender<AppEvent>,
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
    let index = state.read().await.local_index.clone();
    if let Some(index) = index {
        let indexed_query = query.to_owned();
        let found =
            tokio::task::spawn_blocking(move || index.search(peer.id, &indexed_query, 50)).await;
        if let Ok(Ok(results)) = found {
            if !results.is_empty() {
                let _ = events.send(AppEvent::ChatSearch(results));
                return;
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
    events: &UnboundedSender<AppEvent>,
    media: &UnboundedSender<MediaResult>,
) {
    let result = state.write().await.apply_message(peer, &message);
    let Some((delta, change)) = result else {
        // Unknown peer: wait for the next explicit dialog load.
        return;
    };
    let index = delta.from.unwrap_or(0);
    let indexing = match &change {
        MessageChange::Append(snapshot) => Some(snapshot.clone()),
        MessageChange::Replace { message, .. } => Some(message.clone()),
        MessageChange::None => None,
    };
    emit_message_change(events, index, delta, change);
    if let Some(snapshot) = indexing {
        index_messages(state, peer, vec![snapshot]).await;
    }

    let client = state.read().await.client();
    if let (Some(message), Some(client)) = (download, client) {
        queue_downloads(state, &client, peer, [*message], media).await;
    }
}

/// Switch folders and repaint the sidebar from the cached dialog list.
pub(super) async fn select_folder(
    folder: i32,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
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
            guard.visible_dialogs().cloned().collect(),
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
            let mut guard = state.write().await;
            guard.media_tasks.abort_all();
            guard.close_chat();
        }
    }
}
