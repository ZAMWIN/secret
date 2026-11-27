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
    chat_key, get_history, get_profile, list_dialogs, list_folders, new_dialog_iter,
};
use crate::tg::local_index::LocalIndex;
use crate::tg::{downloader, Client, DialogInfo, FolderInfo, MessageInfo, PeerId};
use crate::ui::AppEvent;
use crate::utils::text_parser;

use super::drafts::Drafts;
use super::{
    status_error, AppState, DialogDelta, MediaResult, MessageChange, ALL_FOLDER_ID, DIALOG_LIMIT,
    HISTORY_LIMIT,
};

/// Start one background media download; completion returns to the worker.
pub(super) async fn queue_downloads(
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
pub(super) async fn index_messages(
    state: &RwLock<AppState>,
    peer: PeerId,
    messages: Vec<MessageInfo>,
) {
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

    let _ = events.send(AppEvent::DialogsPageStarted);
    let mut iter = new_dialog_iter(&client);
    let (dialogs_result, folders_result) = tokio::join!(
        list_dialogs(&client, &mut iter, DIALOG_LIMIT),
        list_folders(&client)
    );
    let mut folders = vec![FolderInfo {
        title: "All chats".into(),
        ..FolderInfo::default()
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
                let visible = guard.dialog_snapshot();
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
        Err(err) => {
            let _ = events.send(AppEvent::DialogsPageFinished(false));
            status_error(err, events);
        }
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
            let (added, snapshot) = {
                let mut guard = state.write().await;
                guard.put_dialog_iter(iter, page.exhausted);
                let added = guard.merge_dialogs(page.dialogs);
                let snapshot = (!added.is_empty() && guard.custom_folder().is_some()).then(|| {
                    guard.resolve_visible_selected();
                    (guard.dialog_snapshot(), guard.selected())
                });
                (added, snapshot)
            };
            let total = state.read().await.dialogs.len();
            if let Some((dialogs, selected)) = snapshot {
                let _ = events.send(AppEvent::Dialogs(dialogs));
                let _ = events.send(AppEvent::Selected(
                    selected.map_or(-1, |index| index as i32),
                ));
            } else if !added.is_empty() {
                let _ = events.send(AppEvent::DialogsAppend(added));
            }
            let _ = events.send(AppEvent::DialogsPageFinished(!exhausted));
            let suffix = if exhausted { "" } else { " (scroll for more)" };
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
    drafts: &Drafts,
) {
    load_history_at(index, None, state, events, media, drafts).await;
}

pub(super) async fn load_history_at(
    index: usize,
    target: Option<i32>,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
    media: &UnboundedSender<MediaResult>,
    drafts: &Drafts,
) {
    let Some(dialog) = state.read().await.dialog(index).cloned() else {
        return;
    };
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
        target.map(|id| id.saturating_add(1)),
    )
    .await
    {
        Ok(mut history) => {
            if target.is_some_and(|id| !history.messages.iter().any(|message| message.id == id)) {
                status_error("message is no longer available", events);
                return;
            }
            let count = history.messages.len();
            let indexed = history.messages.clone();
            // Cache and channel each own their snapshot; no shared pointer needed.
            {
                let mut guard = state.write().await;
                guard.media_tasks.abort_all();
                if target.is_none() {
                    history
                        .messages
                        .extend(guard.outbox.messages(dialog.peer.id).cloned());
                }
                guard.set_open(index, dialog.peer.id, history.messages.clone());
                guard.historical = target.is_some();
                guard.history_exhausted = count < HISTORY_LIMIT;
            }
            let _ = events.send(AppEvent::LightboxClose);
            let _ = events.send(AppEvent::Selected(index as i32));
            let _ = events.send(AppEvent::History {
                index,
                messages: history.messages,
                unread: if target.is_some() {
                    0
                } else {
                    dialog.unread_count
                },
                more: count == HISTORY_LIMIT,
                draft: drafts.text(&chat_key(dialog.peer.id)).to_owned(),
            });
            let _ = events.send(AppEvent::Historical(target));
            queue_downloads(state, &client, dialog.peer.id, history.downloads, media).await;
            let _ = events.send(AppEvent::Status(format!("Loaded {count} messages")));
            index_messages(state, dialog.peer.id, indexed).await;
        }
        Err(err) => {
            let _ = events.send(AppEvent::OlderPageFinished);
            status_error(err, events);
        }
    }
}

/// Translate a cached message change into the smallest set of UI events.
pub(super) fn emit_message_change(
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
    if let Some(dialogs) = delta.refresh {
        let _ = events.send(AppEvent::Dialogs(dialogs));
    } else if let (Some(from), Some(to)) = (delta.from, delta.to) {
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

/// Apply an edit to the open message and keep its local search entry current.
pub(super) async fn edit_text(
    index: Option<usize>,
    text: &str,
    msg_id: i32,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) -> bool {
    let Some(index) = index else {
        status_error("select a chat before sending", events);
        return false;
    };
    let body = text.trim();
    if body.is_empty() {
        return false;
    }
    let Some((peer_ref, peer)) = state
        .read()
        .await
        .dialog(index)
        .map(|dialog| (dialog.peer, dialog.peer.id))
    else {
        status_error("selected chat is unavailable", events);
        return false;
    };
    let Some(client) = state.read().await.client() else {
        status_error("no active Telegram session", events);
        return false;
    };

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
            true
        }
        Err(err) => {
            status_error(err, events);
            false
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
    let Some(text) = text else {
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
pub(super) fn latest_editable(messages: &[MessageInfo]) -> Option<i32> {
    messages
        .iter()
        .rev()
        .find(|message| message.is_outgoing && message.id > 0 && !message.text.trim().is_empty())
        .map(|message| message.id)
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
    chat: String,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) {
    let peer = {
        let guard = state.read().await;
        guard.selected().and_then(|index| {
            let dialog = guard.dialog(index)?;
            (chat_key(dialog.peer.id) == chat && dialog.unread_count > 0)
                .then_some((index, dialog.peer))
        })
    };
    let Some((index, peer_ref)) = peer else {
        return;
    };
    let Some(client) = state.read().await.client() else {
        return;
    };
    match actions::mark_as_read(&client, &peer_ref).await {
        Ok(()) => {
            super::organization::clear_unread(
                &mut *state.write().await,
                peer_ref.id,
                Some(index),
                events,
            );
        }
        Err(err) => status_error(err, events),
    }
}

/// Load the account profile independently of the settings screen's navigation.
pub(super) async fn load_profile(client: Client, events: UnboundedSender<AppEvent>) {
    match get_profile(&client).await {
        Ok(profile) => {
            let _ = events.send(AppEvent::Profile(profile));
        }
        Err(err) => status_error(err, &events),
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

/// Open a chat found by global search, inserting it into the dialog cache.
pub(super) async fn pick_search_result(
    index: usize,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
    media: &UnboundedSender<MediaResult>,
    drafts: &Drafts,
) {
    let Some(hit) = state.read().await.search_result(index).cloned() else {
        return;
    };
    let visible = {
        let mut guard = state.write().await;
        let archived = guard
            .dialogs
            .iter()
            .any(|dialog| dialog.peer.id == hit.peer.id && dialog.is_archived);
        guard.set_folder_id(if archived {
            super::ARCHIVE_FOLDER_ID
        } else {
            ALL_FOLDER_ID
        });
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
            kind: hit.kind,
            muted: false,
            unread_mark: false,
        });
        guard.set_search_results(String::new(), Vec::new());
        let _ = events.send(AppEvent::Status(guard.folder_title()));
        guard.dialog_snapshot()
    };
    let target = visible
        .iter()
        .position(|dialog| dialog.peer.id == hit.peer.id);
    let _ = events.send(AppEvent::Dialogs(visible));
    let _ = events.send(AppEvent::SearchCleared);
    if let Some(index) = target {
        load_history_at(index, hit.message_id, state, events, media, drafts).await;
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

pub(super) async fn apply_live_edit(
    peer: PeerId,
    mut message: MessageInfo,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) {
    {
        let mut guard = state.write().await;
        if guard.selected_peer == Some(peer) {
            if let Some((row, cached)) = guard
                .messages
                .iter_mut()
                .enumerate()
                .find(|(_, item)| item.id == message.id)
            {
                message.is_read = cached.is_read;
                message.random_id = cached.random_id;
                *cached = message.clone();
                if let Some(index) = guard.selected() {
                    let _ = events.send(AppEvent::ReplaceMessage {
                        index,
                        row,
                        message: message.clone(),
                    });
                }
            }
        }
    }
    index_messages(state, peer, vec![message]).await;
}

pub(super) async fn apply_live_deletion(
    scope: crate::tg::updates::DeleteScope,
    ids: Vec<i32>,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) {
    let index = {
        let mut guard = state.write().await;
        if let Some((peer, index)) = guard
            .selected_peer
            .filter(|peer| scope.matches(*peer))
            .zip(guard.selected())
        {
            for &id in &ids {
                if let Some(row) = guard.remove_message_by_id(peer, id) {
                    let _ = events.send(AppEvent::DeleteMessage { index, row });
                }
            }
        }
        guard.local_index.clone()
    };
    if let Some(index) = index {
        match tokio::task::spawn_blocking(move || index.remove_deleted(scope, &ids)).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::debug!(%err, "could not remove deleted messages from search"),
            Err(err) => tracing::debug!(%err, "local index job failed"),
        }
    }
}

/// Switch folders and repaint the sidebar from the cached dialog list.
pub(super) async fn select_folder(
    folder: i32,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
) {
    let (visible, selected, title) = {
        let mut guard = state.write().await;
        guard.set_folder_id(folder);
        guard.resolve_visible_selected();
        (
            guard.dialog_snapshot(),
            guard.selected(),
            guard.folder_title(),
        )
    };

    let _ = events.send(AppEvent::Dialogs(visible));
    let _ = events.send(AppEvent::Status(title));
    match selected {
        Some(index) => {
            let _ = events.send(AppEvent::Selected(index as i32));
        }
        None => {
            let _ = events.send(AppEvent::Selected(-1));
            let _ = events.send(AppEvent::LightboxClose);
            let mut guard = state.write().await;
            guard.media_tasks.abort_all();
            guard.close_chat();
        }
    }
}
