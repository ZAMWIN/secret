//! The single writer of application state.
//!
//! [`Worker::run`] owns a [`State`] and drains queued [`UserAction`]s before
//! live protocol events (`tokio::select!` is `biased`). It never holds a lock
//! across an await; the only mutexes live inside the protocol fixture.

mod outgoing;
mod storage;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use rand::Rng;
use tokio::sync::{broadcast, mpsc};

use crate::action::UserAction;
use crate::client::{Acknowledgement, LiveEvent, TgClient};
use crate::delta::{Delta, LoginStep, Status};
use crate::model::{
    AvatarTarget, ChatKind, DeleteScope, MediaKind, MediaLoad, Message, MessageDetail, Preview,
    RasterImage, SendState, StickerPreview,
};
use crate::proxy::ProxyMode;
use crate::reads::ReadQueue;
use crate::state::{State, HISTORY_CAP};

/// Maximum dialogs held in memory.
pub const DIALOG_CAP: usize = 1_000;

/// Messages loaded when a chat is first opened.
///
/// The retained window is [`HISTORY_CAP`]; a smaller first page paints sooner
/// and triggers far fewer `getHistory` round trips (and flood waits), while
/// scrolling up pages the rest.
const INITIAL_HISTORY: usize = 100;
/// A speculative page should leave room for the images already on screen.
const PREVIEW_PREFETCH: usize = 8;

/// Owns state; the only task allowed to mutate it.
pub struct Worker<C: TgClient> {
    client: Arc<C>,
    state: State,
    actions: mpsc::UnboundedReceiver<UserAction>,
    live: broadcast::Receiver<LiveEvent>,
    out: mpsc::UnboundedSender<Delta>,
    /// Coalesced read cursor requests, one in flight per chat.
    reads: ReadQueue,
    reads_done: mpsc::UnboundedReceiver<ReadOutcome>,
    reads_done_tx: mpsc::UnboundedSender<ReadOutcome>,
    /// Unread state saved when a read is queued, restored if the RPC fails.
    read_restore: HashMap<i64, (u32, bool)>,
    /// Background attachment uploads; the worker loop stays responsive.
    uploads: mpsc::UnboundedReceiver<UploadOutcome>,
    uploads_tx: mpsc::UnboundedSender<UploadOutcome>,
    /// Background text sends; a `FLOOD_WAIT` must not freeze the loop.
    sends: mpsc::UnboundedReceiver<SendOutcome>,
    sends_tx: mpsc::UnboundedSender<SendOutcome>,
    storage: storage::Maintenance,
    retry_media: HashMap<i64, RetryMedia>,
    outgoing: outgoing::Outgoing,
    thumbnails: tokio::task::JoinSet<(String, Option<Arc<RasterImage>>)>,
    thumbnail_queue: VecDeque<String>,
    thumbnail_window: Option<usize>,
    manual_thumbnails: bool,
    thumbnail_requests: HashSet<String>,
    /// Local photo and sticker previews, grouped by file in the selected chat.
    cached_previews: VecDeque<(PathBuf, Vec<i64>)>,
    preview_decode: tokio::task::JoinSet<anyhow::Result<tg_core::tg::pixels::Pixels>>,
    search_task: tokio::task::JoinSet<SearchOutcome>,
    profile_photo: tokio::task::JoinSet<Option<(i64, Arc<RasterImage>)>>,
    menu_tasks: tokio::task::JoinSet<()>,
    proxy_checks: tokio::task::JoinSet<(i32, crate::model::ProxyCheck)>,
    recovery_pending: bool,
}

enum RetryMedia {
    File(PathBuf),
    Photo(crate::paste::Photo, Option<crate::paste::Temporary>),
    Sticker(crate::model::StickerRef),
}

struct SearchOutcome {
    query: String,
    epoch: u64,
    selection_epoch: u64,
    hits: Vec<crate::model::SearchHit>,
    errors: Vec<anyhow::Error>,
}

/// Result of one background read request.
struct ReadOutcome {
    chat: i64,
    id: i64,
    ok: bool,
}

/// Result of one background text send.
struct SendOutcome {
    message: Message,
    result: anyhow::Result<Acknowledgement>,
}

/// Result of one background attachment upload.
struct UploadOutcome {
    temporary: Option<crate::paste::Temporary>,
    chat: i64,
    random_id: i64,
    result: anyhow::Result<Message>,
}

/// Whether an error must stay hidden from the user: grammers or `TDLib` RPC
/// 406, the server code reserved for silent failures. Used by the worker and
/// by the shell's connection-error path; failure state is kept by callers.
#[must_use]
pub fn is_ignored_error(error: &anyhow::Error) -> bool {
    tg_core::tg::errors::is_ignored(error) || td_core::is_ignored(error)
}

/// Redact absolute filesystem paths before displaying an error.
fn sanitized(error: &anyhow::Error) -> String {
    tg_core::tg::errors::sanitize_error_text(&format!("{error}"))
}

impl<C: TgClient> Worker<C> {
    /// Build a worker with its action inbox, live event stream and delta outbox.
    pub fn new(
        client: C,
        live: broadcast::Receiver<LiveEvent>,
        actions: mpsc::UnboundedReceiver<UserAction>,
        out: mpsc::UnboundedSender<Delta>,
    ) -> Self {
        let (reads_done_tx, reads_done) = mpsc::unbounded_channel();
        let (uploads_tx, uploads) = mpsc::unbounded_channel();
        let (sends_tx, sends) = mpsc::unbounded_channel();
        // Sign-in can change the route before dialogs load.
        let mut state = State::new();
        state.proxy_settings = client.proxy_settings();
        Self {
            client: Arc::new(client),
            state,
            actions,
            live,
            out,
            reads: ReadQueue::default(),
            reads_done,
            reads_done_tx,
            read_restore: HashMap::new(),
            uploads,
            uploads_tx,
            sends,
            sends_tx,
            storage: storage::Maintenance::default(),
            retry_media: HashMap::new(),
            outgoing: outgoing::Outgoing::default(),
            thumbnails: tokio::task::JoinSet::new(),
            thumbnail_queue: VecDeque::new(),
            thumbnail_window: None,
            manual_thumbnails: false,
            thumbnail_requests: HashSet::new(),
            cached_previews: VecDeque::new(),
            preview_decode: tokio::task::JoinSet::new(),
            search_task: tokio::task::JoinSet::new(),
            profile_photo: tokio::task::JoinSet::new(),
            menu_tasks: tokio::task::JoinSet::new(),
            proxy_checks: tokio::task::JoinSet::new(),
            recovery_pending: false,
        }
    }

    /// Run until both input channels close.
    pub async fn run(&mut self) {
        let mut retry = tokio::time::interval(std::time::Duration::from_secs(15));
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            // Keep only one raster in flight. Repeated scroll events can add
            // recipients to the front entry while its decode is running.
            if self.preview_decode.is_empty() {
                if let Some((path, _)) = self.cached_previews.front() {
                    self.preview_decode
                        .spawn(tg_core::tg::pixels::load(path.clone(), 720));
                }
            }
            let deadline = self.outgoing.deadline();
            tokio::select! {
                biased;
                action = self.actions.recv() => match action {
                    Some(action) => self.handle(action).await,
                    None => break,
                },
                () = async {
                    if let Some(at) = deadline {
                        tokio::time::sleep_until(at).await;
                    }
                }, if deadline.is_some() => self.flush_outgoing(),
                event = self.live.recv() => match event {
                    Ok(event) => self.live_event(event).await,
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(skipped, "live stream lagged; resyncing dialogs and open chat");
                        self.recover_after_lag().await;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                done = self.uploads.recv() => {
                    if let Some(outcome) = done {
                        self.finish_upload(outcome);
                    }
                }
                done = self.sends.recv() => {
                    if let Some(outcome) = done {
                        self.finish_send(outcome);
                    }
                }
                done = self.reads_done.recv() => {
                    if let Some(outcome) = done {
                        self.finish_read(outcome);
                    }
                }
                Some(Ok(result)) = self.search_task.join_next(), if !self.search_task.is_empty() => self.finish_search(result),
                Some(Ok(Some(photo))) = self.profile_photo.join_next(), if !self.profile_photo.is_empty() => self.finish_profile_photo(photo),
                Some(result) = self.thumbnails.join_next(), if !self.thumbnails.is_empty() => {
                    if let Ok(result) = result { self.finish_thumbnail(result); } else { self.start_thumbnails(); }
                }
                Some(result) = self.preview_decode.join_next(), if !self.preview_decode.is_empty() => {
                    self.finish_cached_preview(result.unwrap_or_else(|error| Err(error.into())));
                }
                Some(Ok((id, check))) = self.proxy_checks.join_next(), if !self.proxy_checks.is_empty() => {
                    self.apply(Delta::ProxyChecked {id, check});
                    if self.recovery_pending && self.proxy_checks.is_empty() { self.recover_proxy().await; }
                }
                Some(result) = self.storage.jobs.join_next(), if !self.storage.jobs.is_empty() => {
                    self.finish_storage(result, tokio::time::Instant::now());
                }
                _ = retry.tick() => {
                    self.storage_tick(tokio::time::Instant::now());
                    self.expire_previews();
                    if self.state.login == LoginStep::LoggedIn
                        && !self.state.proxy_connected
                        && self.state.proxy_settings.auto_switch
                        && matches!(self.state.proxy_settings.mode, ProxyMode::Custom(_))
                        && self.proxy_checks.is_empty() {
                        self.refresh_proxies().await;
                        self.recovery_pending=true;
                    }
                }
            }
        }
    }

    /// Apply a change locally and publish it to the UI.
    fn apply(&mut self, mut delta: Delta) {
        if !self.outgoing.prepare(&self.state, &mut delta) {
            return;
        }
        self.publish(delta);
        if self.outgoing.deadline().is_some() {
            self.flush_outgoing();
        }
    }

    fn publish(&mut self, delta: Delta) {
        if matches!(
            delta,
            Delta::EmojiClosed
                | Delta::EmojiToggle
                | Delta::Selected(_)
                | Delta::SignedOut
                | Delta::CacheCleared
                | Delta::Stickers(_)
        ) {
            self.reset_thumbnails();
        }
        if matches!(
            delta,
            Delta::Selected(_) | Delta::SignedOut | Delta::CacheCleared
        ) {
            self.cached_previews.clear();
            self.profile_photo = tokio::task::JoinSet::new();
            self.preview_decode = tokio::task::JoinSet::new();
        }
        if matches!(delta, Delta::Selected(_) | Delta::SignedOut) {
            self.search_task.abort_all();
            self.menu_tasks.abort_all();
        }
        if matches!(delta, Delta::SignedOut) {
            self.storage = storage::Maintenance::default();
            self.proxy_checks = tokio::task::JoinSet::new();
            self.retry_media.clear();
        }
        self.state.apply(delta.clone());
        let _ = self.out.send(delta);
    }

    /// Publish the inbox total used by the title and taskbar overlay.
    fn publish_unread(&mut self) {
        let total: u32 = self
            .state
            .chats
            .iter()
            .filter(|chat| !chat.archived)
            .map(|chat| chat.unread)
            .sum();
        self.apply(Delta::Unread(total));
    }

    async fn handle(&mut self, action: UserAction) {
        match action {
            UserAction::Bootstrap => self.bootstrap().await,
            UserAction::SelectChat(id) => self.select_chat(id).await,
            UserAction::SelectFolder(id) => self.apply(Delta::ActiveFolder(id)),
            UserAction::SetQuery { query, epoch } => {
                self.state.apply(Delta::Query {
                    query: query.clone(),
                    epoch,
                });
                self.search_task.abort_all();
                if query.trim().is_empty() {
                    return;
                }
                let selection_epoch = self.state.selection_epoch();
                let selected = self.state.selected;
                let client = Arc::clone(&self.client);
                self.search_task.spawn(async move {
                    let mut errors = Vec::new();
                    let (global, local) = tokio::join!(client.search(query.clone()), async {
                        match selected {
                            Some(chat) => client.search_in_chat(chat, query.clone()).await,
                            None => Ok(Vec::new()),
                        }
                    });
                    let mut collect = |result: anyhow::Result<Vec<_>>| {
                        result.unwrap_or_else(|error| {
                            errors.push(error);
                            Vec::new()
                        })
                    };
                    let hits = crate::search::merge(collect(local), collect(global));
                    SearchOutcome {
                        query,
                        epoch,
                        selection_epoch,
                        hits,
                        errors,
                    }
                });
            }
            UserAction::Send {
                chat,
                text,
                reply_to,
            } => {
                self.send_to(chat, text, reply_to);
            }
            UserAction::SendSticker { chat, sticker } => {
                if self.state.emoji_open && self.state.selected == Some(chat) {
                    self.send_sticker_to(chat, sticker);
                }
            }
            UserAction::SetAutoDownloadMedia(enabled) => {
                // Shell-originated preference: mirror it into the worker's
                // settings without republishing (the shell already updated
                // its own copy and must not receive its font etc. reset).
                let was_enabled = self.state.settings.auto_download_media;
                self.state.settings.auto_download_media = enabled;
                if enabled != was_enabled {
                    if let Some(start) = self.thumbnail_window {
                        self.reset_thumbnails();
                        self.queue_thumbnails(start);
                    }
                }
                if enabled && !was_enabled {
                    if let Some(chat) = self.state.selected {
                        self.preview_recent(chat);
                    }
                }
            }
            UserAction::SetStorageLimit(limit) => {
                self.state.settings.storage_limit = limit;
            }
            UserAction::Edit { chat, id, text } => {
                // A confirmed edit is must-reach: it targets the chat captured
                // in the action, not whatever is selected now. It is dropped
                // only when the captured feed has no such outgoing row.
                if text.trim().is_empty()
                    || !self.state.messages.get(&chat).is_some_and(|feed| {
                        feed.iter().any(|row| row.id == id && row.can_edit_text())
                    })
                {
                    return;
                }
                match self.client.edit(chat, id, text.clone()).await {
                    Ok(()) => {
                        if let Some(mut message) = self
                            .state
                            .messages
                            .get(&chat)
                            .and_then(|feed| feed.iter().find(|row| row.id == id))
                            .cloned()
                        {
                            message.text = text;
                            message.detail = None;
                            message.rich_text = None;
                            message.edited = true;
                            self.apply(Delta::MessageUpsert(message));
                        }
                        if self.state.editing == Some(id) {
                            self.apply(Delta::Editing(None));
                            self.state.apply(Delta::Draft(String::new()));
                        }
                    }
                    Err(error) => self.report_error("Edit failed", &error),
                }
            }
            UserAction::Attach { chat, path } => self.attach(chat, path),
            UserAction::SendPhoto {
                chat,
                photo,
                caption,
            } => {
                let mut placeholder = Self::attachment_row(chat, MediaKind::Photo, caption);
                placeholder.media_dimensions = Some((photo.preview.width, photo.preview.height));
                placeholder.media_image = Some(Arc::clone(&photo.preview));
                self.upload_photo(placeholder, photo);
            }
            UserAction::Delete { chat, id, revoke } => {
                if id <= 0
                    || !self
                        .state
                        .messages
                        .get(&chat)
                        .is_some_and(|feed| feed.iter().any(|row| row.id == id))
                {
                    return;
                }
                match self.client.delete(chat, vec![id], revoke).await {
                    Ok(()) => self.apply(Delta::MessagesRemoved {
                        scope: DeleteScope::Chat(chat),
                        ids: vec![id],
                    }),
                    Err(error) => self.report_error("Delete failed", &error),
                }
            }
            UserAction::Reply { chat, id } => {
                if self.state.selected == Some(chat) {
                    self.apply(Delta::Reply(Some(id)));
                }
            }
            UserAction::Vote { chat, id, options } => {
                let Some(crate::model::MessageDetail::Poll(poll)) = self.detail(chat, id) else {
                    return;
                };
                if !poll.can_submit(&options) {
                    return;
                }
                if let Err(error) = self.client.vote(chat, id, options).await {
                    self.report_error("Vote failed", &error);
                }
            }
            UserAction::SetTask {
                chat,
                id,
                task,
                done,
            } => {
                let Some(crate::model::MessageDetail::Checklist {
                    tasks,
                    editable: true,
                }) = self.detail(chat, id)
                else {
                    return;
                };
                if !tasks
                    .iter()
                    .any(|item| item.id == task && item.done != done)
                {
                    return;
                }
                if let Err(error) = self.client.set_task(chat, id, task, done).await {
                    self.report_error("Checklist update failed", &error);
                }
            }
            UserAction::React { chat, id, emoji } => {
                let previous = self
                    .state
                    .messages
                    .get(&chat)
                    .and_then(|feed| feed.iter().find(|row| row.id == id))
                    .map(|row| row.reactions.clone());
                if let Some(previous) = previous {
                    let mut optimistic = previous.clone();
                    crate::model::toggle_reaction(&mut optimistic, &emoji);
                    self.apply(Delta::Reactions {
                        chat_id: chat,
                        message_id: id,
                        reactions: optimistic,
                    });
                    if let Err(error) = self.client.react(chat, id, emoji).await {
                        self.apply(Delta::Reactions {
                            chat_id: chat,
                            message_id: id,
                            reactions: previous,
                        });
                        self.report_error("Reaction failed", &error);
                    }
                } else if let Err(error) = self.client.react(chat, id, emoji).await {
                    self.report_error("Reaction failed", &error);
                }
            }
            UserAction::RequestMenu { chat, id, request } => {
                self.menu_tasks.shutdown().await;
                let client = Arc::clone(&self.client);
                let out = self.out.clone();
                self.menu_tasks.spawn(async move {
                    let rights = client.menu_rights(chat, id).await.ok();
                    let _ = out.send(Delta::MenuRights { request, rights });
                });
                let client = Arc::clone(&self.client);
                let out = self.out.clone();
                self.menu_tasks.spawn(async move {
                    let emojis = client
                        .available_reactions(chat, id)
                        .await
                        .unwrap_or_default();
                    let _ = out.send(Delta::MenuReactions { request, emojis });
                });
            }
            UserAction::CopyMessageLink { chat, id } => {
                match self.client.message_link(chat, id).await {
                    Ok(url) => self.apply(Delta::CopyLink(url)),
                    Err(error) => self.report_error("Could not copy message link", &error),
                }
            }
            UserAction::RequestAvailableReactions { chat, id } => {
                match self.client.available_reactions(chat, id).await {
                    Ok(emojis) => self.apply(Delta::AvailableReactions { chat, id, emojis }),
                    Err(error) => self.report_error("Could not load reactions", &error),
                }
            }
            UserAction::CancelReply => self.apply(Delta::Reply(None)),
            UserAction::Forward { from, ids, to } => {
                match self.client.forward(from, ids, to).await {
                    Ok(messages) => {
                        for message in messages {
                            self.apply(Delta::MessageUpsert(message));
                        }
                    }
                    Err(error) => self.report_error("Forward failed", &error),
                }
            }
            UserAction::Pin { chat, pin } => {
                if self.client.pin(chat, pin).await.is_ok() {
                    if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat).cloned()
                    {
                        found.pinned = pin;
                        self.apply(Delta::ChatUpsert(found));
                    }
                }
            }
            UserAction::PinMessage { chat, id } => {
                if self.client.pin_message(chat, id).await.is_ok() {
                    self.refresh_pinned(chat).await;
                }
            }
            UserAction::UnpinMessage { chat, id } => {
                if self.client.unpin_message(chat, id).await.is_ok() {
                    self.refresh_pinned(chat).await;
                }
            }
            UserAction::SetBlocked { chat, blocked } => {
                if self.client.set_blocked(chat, blocked).await.is_ok() {
                    // Refresh the dock data so Block/Unblock flips in place.
                    if let Ok(profile) = self.client.profile(chat).await {
                        self.apply(Delta::Profile(Some(profile)));
                    }
                }
            }
            UserAction::ClearHistory { chat } => {
                if self.client.clear_history(chat).await.is_ok() {
                    self.outgoing.clear_chat(chat);
                    self.apply(Delta::Messages {
                        chat_id: chat,
                        messages: Vec::new(),
                        prepend: false,
                    });
                    self.apply(Delta::PinnedMessage {
                        chat_id: chat,
                        message: None,
                    });
                }
            }
            UserAction::DeleteChat { chat } => {
                if self.client.delete_chat(chat).await.is_ok() {
                    self.apply(Delta::ChatRemoved(chat));
                    if self.state.selected == Some(chat) {
                        if let Some(first) = self.state.chats.first().map(|first| first.id) {
                            self.select_chat_with_timing(first, None).await;
                        } else {
                            self.apply(Delta::Selected(None));
                            self.apply(Delta::PinnedMessage {
                                chat_id: chat,
                                message: None,
                            });
                        }
                    }
                }
            }
            UserAction::RefreshProxies => {
                if self.state.login != LoginStep::LoggedIn {
                    self.publish_proxy_state();
                }
                self.refresh_proxies().await;
            }
            UserAction::SetAutoSwitch(auto_switch) => {
                self.apply(Delta::ProxySettings(crate::proxy::ProxySettings {
                    auto_switch,
                    ..self.state.proxy_settings
                }));
            }
            UserAction::SetIpv6(ipv6) => match self.client.prefer_ipv6(ipv6).await {
                Ok(()) => self.apply(Delta::ProxySettings(crate::proxy::ProxySettings {
                    ipv6,
                    ..self.state.proxy_settings
                })),
                Err(error) if !is_ignored_error(&error) => {
                    self.apply(Delta::Toast("Could not apply IPv6 preference".into()))
                }
                Err(_) => {}
            },
            UserAction::UseSystemProxy => match self.client.use_system_proxy().await {
                Ok(()) => self.proxy_route_changed(ProxyMode::System).await,
                Err(error) if !is_ignored_error(&error) => self.apply(Delta::Toast(
                    "Windows proxy unavailable. Configure a manual proxy in Windows settings."
                        .into(),
                )),
                Err(_) => {}
            },
            UserAction::SetProxyEnabled { id, enabled } => {
                self.select_proxy(id, enabled).await;
            }
            UserAction::DisableProxies => {
                self.select_proxy(0, false).await;
            }
            UserAction::RemoveProxy { id } => {
                if self.state.proxies.iter().any(|p| p.id == id && p.enabled) {
                    self.apply(Delta::Toast(
                        "Select a different route before removing the active proxy".into(),
                    ));
                    return;
                }
                self.proxy_op(self.client.remove_proxy(id).await).await;
            }
            UserAction::AddProxy { spec } => match self.client.add_proxy(spec).await {
                Ok(id) => self.proxy_route_changed(ProxyMode::Custom(id)).await,
                Err(error) => self.proxy_op(Err(error)).await,
            },
            UserAction::EditProxy {
                id,
                spec,
                keep_auth,
            } => {
                let result = self.client.edit_proxy(id, spec, keep_auth).await;
                if result.is_ok() && self.state.proxies.iter().any(|p| p.enabled && p.id == id) {
                    self.proxy_route_changed(ProxyMode::Custom(id)).await;
                } else {
                    self.proxy_op(result).await;
                }
            }
            UserAction::CreateFolder { spec } => {
                if self.client.create_folder(spec).await.is_ok() {
                    self.refresh_folders().await;
                }
            }
            UserAction::EditFolder { server_id, spec } => {
                if self.client.edit_folder(server_id, spec).await.is_ok() {
                    self.refresh_folders().await;
                }
            }
            UserAction::DeleteFolder { server_id } => {
                if self.client.delete_folder(server_id).await.is_ok() {
                    self.refresh_folders().await;
                }
            }
            UserAction::ReorderFolders { server_ids } => {
                if self.client.reorder_folders(server_ids).await.is_ok() {
                    self.refresh_folders().await;
                }
            }
            UserAction::SetMuted { chat, muted } => match self.client.mute(chat, muted).await {
                Ok(()) => {
                    if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat).cloned()
                    {
                        found.muted = muted;
                        self.apply(Delta::ChatUpsert(found));
                    }
                }
                Err(error) => self.report_error("Mute failed", &error),
            },
            UserAction::Archive { chat, archive } => {
                if self.client.archive(chat, archive).await.is_ok() {
                    if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat).cloned()
                    {
                        found.archived = archive;
                        self.apply(Delta::ChatUpsert(found));
                    }
                }
            }
            UserAction::MarkRead { chat } => {
                if let Some(newest) = self
                    .state
                    .messages
                    .get(&chat)
                    .and_then(|feed| feed.iter().rev().find(|row| row.id > 0))
                    .map(|row| row.id)
                {
                    self.queue_read(chat, newest);
                }
                self.remember_unread(chat);
            }
            UserAction::LoadOlder(chat) => self.load_older(chat).await,
            UserAction::LoadNewer(chat) => self.load_newer(chat).await,
            UserAction::RequestMedia { chat, message_ids } => {
                if self.state.selected == Some(chat) {
                    let ids: Vec<_> = self
                        .state
                        .open_messages()
                        .iter()
                        .filter(|m| m.media_image.is_some() && message_ids.contains(&m.id))
                        .map(|m| m.id)
                        .take(32)
                        .collect();
                    if !ids.is_empty() {
                        self.apply(Delta::PreviewsSeen { chat_id: chat, ids });
                    }
                }
                self.spawn_media_requests(chat, message_ids)
            }
            UserAction::DownloadAttachment { chat, message_id } => {
                self.download_attachment(chat, message_id)
            }
            UserAction::LoadPhotoPreview { chat, message_id } => {
                if self.state.selected == Some(chat)
                    && self.state.open_messages().iter().any(|row| {
                        row.id == message_id
                            && row.id > 0
                            && row.media == Some(MediaKind::Photo)
                            && row.media_pending()
                    })
                {
                    self.request_previews(chat, vec![message_id], true);
                }
            }
            UserAction::RequestFullPhoto { chat, message_id } => {
                if let Err(error) = self.client.request_full_photo(chat, message_id).await {
                    if is_ignored_error(&error) {
                        return;
                    }
                    self.apply(Delta::FullPhotoFailed {
                        chat_id: chat,
                        message_id,
                        error: sanitized(&error),
                    });
                }
            }
            UserAction::RequestAvatars(targets) => self.spawn_avatar_requests(targets),
            UserAction::JumpTo { chat, id } => self.jump_to(chat, id).await,
            UserAction::BeginEdit { chat, id } => {
                if self.state.selected != Some(chat) {
                    return;
                }
                let text = self
                    .state
                    .open_messages()
                    .iter()
                    .find(|m| m.id == id && m.can_edit_text())
                    .map(|m| m.text.clone());
                let Some(text) = text else {
                    return;
                };
                self.apply(Delta::Editing(Some(id)));
                self.apply(Delta::Draft(text));
            }
            UserAction::EditLast => {
                if let Some(message) = self
                    .state
                    .open_messages()
                    .iter()
                    .rev()
                    .find(|m| m.can_edit_text())
                {
                    let id = message.id;
                    let text = message.text.clone();
                    self.apply(Delta::Editing(Some(id)));
                    self.apply(Delta::Draft(text));
                }
            }
            UserAction::CancelEdit => {
                self.apply(Delta::Editing(None));
                self.state.apply(Delta::Draft(String::new()));
            }
            UserAction::ToggleEmoji => self.apply(Delta::EmojiToggle),
            UserAction::CloseEmoji => self.apply(Delta::EmojiClosed),
            UserAction::StickerWindow(start) => self.queue_thumbnails(start),
            UserAction::LeaveStickers => self.reset_thumbnails(),
            UserAction::LoadStickerPreviews => {
                if let Some(start) = self.thumbnail_window {
                    if !self.manual_thumbnails && !self.state.settings.auto_download_media {
                        self.reset_thumbnails();
                        self.manual_thumbnails = true;
                    }
                    self.queue_thumbnails(start);
                }
            }
            UserAction::InsertEmoji(emoji) => {
                let mut draft = self.state.draft.clone();
                draft.push_str(&emoji);
                self.apply(Delta::Draft(draft));
            }
            UserAction::SetTyping { chat } => {
                if self.state.selected == Some(chat) {
                    let client = Arc::clone(&self.client);
                    tokio::spawn(async move {
                        let _ = client.typing(chat).await;
                    });
                }
            }
            UserAction::OpenProfile(chat) => {
                if self.state.selected != Some(chat) {
                    return;
                }
                self.profile_photo = tokio::task::JoinSet::new();
                match self.client.profile(chat).await {
                    Ok(profile) => {
                        self.apply(Delta::Profile(Some(profile)));
                        if self.state.chats.iter().any(|c| c.id == chat && c.has_photo) {
                            let client = Arc::clone(&self.client);
                            self.profile_photo.spawn(async move {
                                client.profile_photo(chat).await.map(|image| (chat, image))
                            });
                        }
                    }
                    Err(error) => self.report_error("Profile failed", &error),
                }
            }
            UserAction::CloseProfile => {
                self.profile_photo = tokio::task::JoinSet::new();
                self.apply(Delta::Profile(None));
            }
            UserAction::ClearCache => self.request_clear(),
            UserAction::Logout => match self.client.sign_out().await {
                Ok(()) => self.apply(Delta::SignedOut),
                Err(error) => self.report_error("Sign out failed", &error),
            },
            UserAction::LoginPhone(phone) => {
                self.login_step(self.client.login_phone(phone).await).await;
            }
            UserAction::LoginCode(code) => {
                self.login_step(self.client.login_code(code).await).await;
            }
            UserAction::LoginPassword(password) => {
                self.login_step(self.client.login_password(password).await)
                    .await;
            }
            UserAction::LoginQrCode => self.login_step(self.client.login_qr().await).await,
            UserAction::LoginQrWait => self.login_step(self.client.login_qr_wait().await).await,
            UserAction::RestoreUnsent(messages) => {
                if self.state.login == LoginStep::LoggedIn {
                    for mut message in messages {
                        message.state = SendState::Failed;
                        self.apply(Delta::MessageUpsert(message));
                    }
                }
            }
            UserAction::Retry { chat, id } => {
                if let Some(mut message) = self
                    .state
                    .messages
                    .get(&chat)
                    .and_then(|feed| {
                        feed.iter()
                            .find(|m| m.id == id && m.state == SendState::Failed)
                    })
                    .cloned()
                {
                    message.state = SendState::Sending;
                    match self.retry_media.remove(&message.random_id) {
                        Some(RetryMedia::File(path)) => self.upload(message, path),
                        Some(RetryMedia::Photo(photo, _)) => self.upload_photo(message, photo),
                        Some(RetryMedia::Sticker(sticker)) => {
                            self.deliver_sticker(message, sticker);
                        }
                        None if message.media.is_none() => self.deliver(message),
                        None => {
                            self.apply(Delta::Toast("Please select the attachment again".into()));
                        }
                    }
                }
            }
            UserAction::DismissFailed { chat, id } => {
                if let Some(row) = self.state.messages.get(&chat).and_then(|feed| {
                    feed.iter()
                        .find(|row| row.id == id && row.state == SendState::Failed)
                }) {
                    self.retry_media.remove(&row.random_id);
                }
                if self.state.messages.get(&chat).is_some_and(|feed| {
                    feed.iter()
                        .any(|row| row.id == id && row.state == SendState::Failed)
                }) {
                    self.apply(Delta::MessagesRemoved {
                        scope: DeleteScope::Chat(chat),
                        ids: vec![id],
                    });
                }
            }
        }
    }

    fn finish_search(&mut self, result: SearchOutcome) {
        if self.state.search_epoch() != result.epoch
            || self.state.selection_epoch() != result.selection_epoch
        {
            return;
        }
        for error in result.errors {
            self.report_error("Search failed", &error);
        }
        self.apply(Delta::Search {
            query: result.query,
            hits: result.hits,
            epoch: result.epoch,
            selection_epoch: result.selection_epoch,
        });
    }

    fn detail(&self, chat: i64, id: i64) -> Option<&crate::model::MessageDetail> {
        self.state
            .messages
            .get(&chat)?
            .iter()
            .find(|m| m.id == id && id > 0)?
            .detail
            .as_deref()
    }

    /// Show a failure unless the server asked for silence (code 406).
    fn report_error(&mut self, action: &str, error: &anyhow::Error) {
        if is_ignored_error(error) {
            return;
        }
        self.apply(Delta::Toast(format!("{action}: {}", sanitized(error))));
    }

    /// Publish a connection/status failure unless it should stay silent.
    fn report_status_error(&mut self, error: &anyhow::Error) {
        if is_ignored_error(error) {
            return;
        }
        self.apply(Delta::Status(Status::Error(sanitized(error))));
    }

    async fn login_step(&mut self, result: anyhow::Result<LoginStep>) {
        match result {
            Ok(LoginStep::LoggedIn) => self.bootstrap().await,
            Ok(step) => self.apply(Delta::Login(step)),
            Err(error) if is_ignored_error(&error) => self.apply(Delta::LoginIdle),
            Err(error) => self.apply(Delta::LoginError(tg_core::tg::errors::sanitize_error_text(
                &format!("{error:#}"),
            ))),
        }
    }

    fn publish_proxy_state(&mut self) {
        self.apply(Delta::ProxySettings(self.state.proxy_settings));
        self.apply(Delta::ProxyConnected(self.client.connected()));
    }

    async fn bootstrap(&mut self) {
        self.publish_proxy_state();
        let bootstrap_started = tg_core::perf::start();
        self.apply(Delta::Loading(true));
        let chats = match self.client.chats().await {
            Ok(chats) => chats,
            Err(error) => {
                tg_core::perf::record("bootstrap_total", bootstrap_started);
                if is_ignored_error(&error) {
                    // 406 stays silent, but the retryable failed screen remains.
                    self.apply(Delta::Login(LoginStep::Failed(String::new())));
                } else {
                    let reason = format!(
                        "Load dialogs: {}",
                        tg_core::tg::errors::sanitize_error_text(&format!("{error:#}"))
                    );
                    self.apply(Delta::Status(Status::Error(reason.clone())));
                    self.apply(Delta::Login(LoginStep::Failed(reason)));
                }
                self.apply(Delta::Loading(false));
                return;
            }
        };
        self.apply(Delta::Status(Status::Online));
        self.apply(Delta::Chats(chats.into_iter().take(DIALOG_CAP).collect()));
        self.publish_unread();
        if let Ok(folders) = self.client.folders().await {
            self.apply(Delta::Folders(folders));
        }
        if let Ok(Some(me)) = self.client.me().await {
            self.apply(Delta::Me(me));
        }
        self.refresh_proxies().await;
        if let Ok(stickers) = self.client.stickers().await {
            self.apply(Delta::Stickers(stickers));
        }
        let first = self.state.chats.first().map(|chat| chat.id);
        if let Some(id) = first {
            self.select_chat_with_timing(id, bootstrap_started).await;
        }
        self.apply(Delta::Login(LoginStep::LoggedIn));
        self.apply(Delta::Loading(false));
        tg_core::perf::mark_once("bootstrap_done");
        tg_core::perf::record("bootstrap_total", bootstrap_started);
        self.arm_storage();
    }

    async fn select_chat(&mut self, id: i64) {
        self.select_chat_with_timing(id, None).await;
    }

    /// Reload the full folder list into State (folder mutations).
    async fn refresh_folders(&mut self) {
        if let Ok(folders) = self.client.folders().await {
            self.apply(Delta::Folders(folders));
        }
    }

    async fn proxy_route_changed(&mut self, mode: ProxyMode) {
        self.apply(Delta::ProxyConnected(false));
        self.apply(Delta::ProxySettings(crate::proxy::ProxySettings {
            mode,
            ..self.state.proxy_settings
        }));
        self.refresh_proxies().await;
    }

    async fn select_proxy(&mut self, id: i32, enabled: bool) {
        if enabled && self.state.proxies.iter().any(|p| p.id == id && p.enabled) {
            self.apply(Delta::ProxySettings(crate::proxy::ProxySettings {
                mode: ProxyMode::Custom(id),
                ..self.state.proxy_settings
            }));
            self.refresh_proxies().await;
            return;
        }
        let (result, mode) = if enabled {
            (
                self.client.set_proxy_enabled(id, true).await,
                ProxyMode::Custom(id),
            )
        } else {
            (self.client.disable_proxies().await, ProxyMode::Direct)
        };
        match result {
            Ok(()) => self.proxy_route_changed(mode).await,
            Err(error) => self.proxy_op(Err(error)).await,
        }
    }

    fn finish_profile_photo(&mut self, (chat, image): (i64, Arc<RasterImage>)) {
        if self
            .state
            .profile
            .as_ref()
            .is_some_and(|p| p.chat_id == chat)
            && self.state.selected == Some(chat)
        {
            self.apply(Delta::ProfilePhoto { chat, image });
        }
    }

    async fn recover_proxy(&mut self) {
        self.recovery_pending = false;
        if self.state.proxy_connected {
            return;
        }
        if let Some(id) = crate::proxy::fallback(self.state.proxy_settings, &self.state.proxies) {
            self.select_proxy(id, true).await;
        }
    }

    /// Reload the registered proxy list into State.
    async fn refresh_proxies(&mut self) {
        self.recovery_pending = false;
        // Discard results even if the new list fails to load.
        self.proxy_checks = tokio::task::JoinSet::new();
        use crate::model::ProxyCheck;
        let proxies = match self.client.proxies().await {
            Ok(proxies) => proxies,
            Err(error) => {
                if !is_ignored_error(&error) {
                    self.apply(Delta::Toast("Could not refresh proxies".into()));
                }
                return;
            }
        };
        let slots = Arc::new(tokio::sync::Semaphore::new(4));
        for proxy in &proxies {
            let id = proxy.id;
            let client = Arc::clone(&self.client);
            let slots = Arc::clone(&slots);
            self.proxy_checks.spawn(async move {
                let _permit = slots.acquire().await;
                let check = match tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    client.ping_proxy(id),
                )
                .await
                {
                    Ok(Ok(time)) => ProxyCheck::Available(time),
                    _ => ProxyCheck::Unavailable,
                };
                (id, check)
            });
        }
        self.apply(Delta::Proxies(proxies));
    }

    /// Run a proxy mutation, refresh the list on success and surface
    /// a sanitized status error on failure.
    async fn proxy_op(&mut self, result: anyhow::Result<()>) {
        match result {
            Ok(()) => self.refresh_proxies().await,
            Err(error) => {
                if !is_ignored_error(&error) {
                    self.apply(Delta::Toast("Could not update proxy settings".into()));
                }
            }
        }
    }

    /// Refetch the chat's pinned message into State (pin/unpin follow-up).
    async fn refresh_pinned(&mut self, chat_id: i64) {
        if let Ok(pinned) = self.client.pinned_message(chat_id).await {
            self.apply(Delta::PinnedMessage {
                chat_id,
                message: pinned,
            });
        }
    }

    async fn select_chat_with_timing(
        &mut self,
        id: i64,
        first_history_started: Option<std::time::Instant>,
    ) {
        self.apply(Delta::Selected(Some(id)));
        self.apply(Delta::Profile(None));
        self.apply(Delta::PinnedMessage {
            chat_id: id,
            message: None,
        });
        self.apply(Delta::Typing(None));
        self.apply(Delta::Reply(None));
        self.apply(Delta::Editing(None));
        let history = self.client.history(id, i64::MAX, INITIAL_HISTORY).await;
        tg_core::perf::mark_once("first_history");
        tg_core::perf::record("first_history", first_history_started);
        match history {
            Ok(messages) => {
                let newest = messages.last().map(|message| message.id);
                let kind = self
                    .state
                    .chats
                    .iter()
                    .find(|chat| chat.id == id)
                    .map(|chat| chat.kind);
                let avatar_targets =
                    group_sender_avatar_targets(&messages, id, kind, &self.state.sender_avatars);
                self.apply(Delta::Messages {
                    chat_id: id,
                    messages,
                    prepend: false,
                });
                self.preview_recent(id);
                self.refresh_pinned(id).await;
                self.spawn_avatar_requests(avatar_targets);
                if let Some(message_id) = newest {
                    self.queue_read(id, message_id);
                    self.remember_unread(id);
                }
            }
            Err(error) => self.report_status_error(&error),
        }
    }

    /// Open `chat` and page the history window so `id` is the newest row.
    async fn jump_to(&mut self, chat: i64, id: i64) {
        let loaded = self
            .state
            .messages
            .get(&chat)
            .is_some_and(|feed| feed.iter().any(|message| message.id == id));
        if self.state.selected != Some(chat) {
            self.apply(Delta::Selected(Some(chat)));
        }
        if id <= 0 {
            if self.state.messages.get(&chat).is_none_or(Vec::is_empty) {
                self.select_chat(chat).await;
            }
            return;
        }
        if loaded {
            if self.state.messages.get(&chat).is_none_or(Vec::is_empty) {
                self.select_chat(chat).await;
            }
            // The reply target is already in the open page; the UI only has
            // to bring it into view instead of reloading the conversation.
            self.spawn_media_requests(chat, vec![id]);
            self.apply(Delta::ScrollTo {
                chat_id: chat,
                message_id: id,
            });
            return;
        }
        let offset = id.saturating_add(1);
        match self.client.history(chat, offset, HISTORY_CAP).await {
            Ok(messages) if !messages.is_empty() => {
                let media_ids = messages
                    .iter()
                    .rev()
                    .filter(|message| message.needs_preview())
                    .take(PREVIEW_PREFETCH)
                    .map(|message| message.id)
                    .collect();
                let kind = self
                    .state
                    .chats
                    .iter()
                    .find(|row| row.id == chat)
                    .map(|row| row.kind);
                let avatar_targets =
                    group_sender_avatar_targets(&messages, chat, kind, &self.state.sender_avatars);
                self.apply(Delta::Messages {
                    chat_id: chat,
                    messages,
                    prepend: false,
                });
                self.apply(Delta::ScrollTo {
                    chat_id: chat,
                    message_id: id,
                });
                self.spawn_media_requests(chat, media_ids);
                self.spawn_avatar_requests(avatar_targets);
            }
            Ok(_) => self.select_chat(chat).await,
            Err(error) => self.report_status_error(&error),
        }
    }

    async fn load_older(&mut self, chat: i64) {
        let offset = self
            .state
            .messages
            .get(&chat)
            .and_then(|feed| feed.first())
            .map_or(i64::MAX, |m| m.id);
        match self.client.history(chat, offset, HISTORY_CAP).await {
            Ok(messages) if !messages.is_empty() => {
                let media_ids = messages
                    .iter()
                    .rev()
                    .filter(|message| message.needs_preview())
                    .take(PREVIEW_PREFETCH)
                    .map(|message| message.id)
                    .collect();
                let kind = self
                    .state
                    .chats
                    .iter()
                    .find(|row| row.id == chat)
                    .map(|row| row.kind);
                let avatar_targets =
                    group_sender_avatar_targets(&messages, chat, kind, &self.state.sender_avatars);
                self.apply(Delta::Messages {
                    chat_id: chat,
                    messages,
                    prepend: true,
                });
                self.spawn_media_requests(chat, media_ids);
                self.spawn_avatar_requests(avatar_targets);
            }
            Ok(_) => {}
            Err(error) => {
                self.apply(Delta::PageLoadFailed { chat_id: chat });
                self.report_status_error(&error);
            }
        }
    }

    /// Restore the newest tail after paging up trimmed it away: fetch the
    /// newest page and append only rows past the loaded window's tail.
    async fn load_newer(&mut self, chat: i64) {
        let newest = self
            .state
            .messages
            .get(&chat)
            .and_then(|feed| feed.iter().rfind(|row| row.id > 0))
            .map(|row| row.id);
        let Some(newest) = newest else {
            return;
        };
        match self.client.history(chat, i64::MAX, HISTORY_CAP).await {
            Ok(messages) => {
                let messages: Vec<_> = messages
                    .into_iter()
                    .filter(|message| message.id > newest)
                    .collect();
                if messages.is_empty() {
                    return;
                }
                let media_ids = messages
                    .iter()
                    .rev()
                    .filter(|message| message.needs_preview())
                    .take(PREVIEW_PREFETCH)
                    .map(|message| message.id)
                    .collect();
                let kind = self
                    .state
                    .chats
                    .iter()
                    .find(|row| row.id == chat)
                    .map(|row| row.kind);
                let avatar_targets =
                    group_sender_avatar_targets(&messages, chat, kind, &self.state.sender_avatars);
                self.apply(Delta::MessagesAppend {
                    chat_id: chat,
                    messages,
                });
                self.spawn_media_requests(chat, media_ids);
                self.spawn_avatar_requests(avatar_targets);
            }
            Err(error) => {
                self.apply(Delta::PageLoadFailed { chat_id: chat });
                self.report_status_error(&error);
            }
        }
    }

    fn send_to(&mut self, chat_id: i64, text: String, reply_to: Option<i64>) {
        if text.trim().is_empty() {
            return;
        }
        let random_id = rand::thread_rng().gen_range(1..i64::MAX);
        let message = Message {
            id: -random_id,
            chat_id,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0x52_88_c1,
            text,
            rich_text: None,
            detail: None,
            date: now(),
            outgoing: true,
            state: SendState::Sending,
            reply: reply_to.map(|id| {
                self.state
                    .messages
                    .get(&chat_id)
                    .and_then(|feed| feed.iter().find(|row| row.id == id))
                    .map_or_else(
                        || crate::model::Reply {
                            id,
                            sender: "Message".into(),
                            snippet: "Original message".into(),
                        },
                        crate::model::Reply::from_message,
                    )
            }),
            media: None,
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            reactions: Vec::new(),
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
            random_id,
        };
        self.deliver(message);
    }

    /// Drop the current grid's tasks and any one-time download permission.
    fn reset_thumbnails(&mut self) {
        self.thumbnails = tokio::task::JoinSet::new();
        self.thumbnail_queue.clear();
        self.thumbnail_requests.clear();
        self.thumbnail_window = None;
        self.manual_thumbnails = false;
    }

    fn queue_thumbnails(&mut self, start: usize) {
        if !self.state.emoji_open {
            return;
        }
        if self
            .thumbnail_window
            .is_some_and(|previous| previous != start)
        {
            self.manual_thumbnails = false;
            for id in self.thumbnail_queue.drain(..) {
                self.thumbnail_requests.remove(&id);
            }
        }
        self.thumbnail_window = Some(start);
        for sticker in self.state.stickers.iter().skip(start).take(30) {
            if sticker.has_preview
                && !self.state.sticker_images.contains_key(&sticker.remote_id)
                && self.thumbnail_requests.insert(sticker.remote_id.clone())
            {
                self.thumbnail_queue.push_back(sticker.remote_id.clone());
            }
        }
        self.start_thumbnails();
    }

    fn start_thumbnails(&mut self) {
        while self.thumbnails.len() < 4 {
            let Some(original) = self.thumbnail_queue.pop_front() else {
                break;
            };
            let client = Arc::clone(&self.client);
            let auto = self.state.settings.auto_download_media || self.manual_thumbnails;
            self.thumbnails.spawn(async move {
                let image = tokio::time::timeout(
                    std::time::Duration::from_secs(12),
                    client.sticker_thumbnail(&original, auto),
                )
                .await
                .ok()
                .flatten();
                (original, image)
            });
        }
    }

    fn finish_thumbnail(&mut self, (remote_id, image): (String, Option<Arc<RasterImage>>)) {
        self.thumbnail_requests.remove(&remote_id);
        if let Some(image) = image {
            self.apply(Delta::StickerImage { remote_id, image });
        }
        self.start_thumbnails();
    }

    /// Optimistic sticker send, acknowledged by the same path as text.
    fn send_sticker_to(&mut self, chat_id: i64, sticker: crate::model::StickerRef) {
        let random_id = rand::thread_rng().gen_range(1..i64::MAX);
        let message = Message {
            id: -random_id,
            chat_id,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0x52_88_c1,
            text: String::new(),
            rich_text: None,
            detail: Some(Arc::new(MessageDetail::Sticker {
                emoji: sticker.emoji.clone(),
                preview: if sticker.has_preview {
                    StickerPreview::Available
                } else {
                    StickerPreview::Missing
                },
            })),
            date: now(),
            outgoing: true,
            state: SendState::Sending,
            reply: None,
            media: Some(crate::model::MediaKind::Sticker),
            media_duration: 0,
            author_signature: String::new(),
            media_dimensions: Some((sticker.width.max(1), sticker.height.max(1))),
            media_path: None,
            media_image: None,
            edited: false,
            reactions: Vec::new(),
            views: 0,
            random_id,
        };
        self.deliver_sticker(message, sticker);
    }

    fn deliver_sticker(&mut self, message: Message, sticker: crate::model::StickerRef) {
        self.retry_media
            .insert(message.random_id, RetryMedia::Sticker(sticker.clone()));
        self.apply(Delta::MessageUpsert(message.clone()));
        if self.state.emoji_open {
            self.apply(Delta::EmojiClosed);
        }
        let client = Arc::clone(&self.client);
        let out = self.sends_tx.clone();
        tokio::spawn(async move {
            let result = client.send_sticker(message.clone(), sticker).await;
            let _ = out.send(SendOutcome { message, result });
        });
    }

    /// Publish the optimistic row and send in the background.
    fn deliver(&mut self, message: Message) {
        self.apply(Delta::MessageUpsert(message.clone()));
        let client = Arc::clone(&self.client);
        let out = self.sends_tx.clone();
        tokio::spawn(async move {
            let result = client.send(message.clone()).await;
            let _ = out.send(SendOutcome { message, result });
        });
    }

    /// Apply the result of a background send to the optimistic row.
    fn finish_send(&mut self, outcome: SendOutcome) {
        let random_id = outcome.message.random_id;
        let Some(row) = self
            .state
            .messages
            .get(&outcome.message.chat_id)
            .and_then(|feed| feed.iter().find(|row| row.random_id == random_id))
        else {
            return;
        };
        if row.state != SendState::Sending {
            return;
        }
        match outcome.result {
            Ok(Acknowledgement { id, date }) => {
                // A pending TDLib response keeps the optimistic id until the live result.
                if id == outcome.message.id {
                    return;
                }
                let mut accepted = outcome.message;
                accepted.id = id;
                accepted.date = date;
                self.accept_send(accepted);
            }
            Err(error) => {
                let mut failed = outcome.message;
                failed.state = SendState::Failed;
                self.apply(Delta::MessageUpsert(failed));
                self.report_error("Send failed", &error);
            }
        }
    }

    /// Request a preview only if the merged server row still needs one.
    fn accept_send(&mut self, mut message: Message) {
        let chat = message.chat_id;
        let id = message.id;
        let media = self.retry_media.remove(&message.random_id);
        let sent_media = media.is_some();
        if let Some(RetryMedia::Photo(photo, _)) = media {
            if !message.edited
                && message.media == Some(MediaKind::Photo)
                && message.media_image.is_none()
            {
                message.media_image = Some(photo.preview);
            }
        }
        message.state = SendState::Sent;
        self.apply(Delta::MessageUpsert(message));
        if sent_media
            && self.state.selected == Some(chat)
            && self
                .state
                .open_messages()
                .iter()
                .any(|row| row.id == id && row.needs_preview())
        {
            self.spawn_media_requests(chat, vec![id]);
        }
    }

    /// Publish a placeholder row and upload in the background.
    ///
    /// A large photo or video must never stall the biased select loop: actions
    /// and live events keep flowing while the upload runs.
    fn attach(&mut self, chat: i64, path: PathBuf) {
        let name = path.file_name().map_or_else(
            || "Attachment".into(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.upload(
            Self::attachment_row(chat, MediaKind::from_path(&path), name),
            path,
        );
    }

    fn attachment_row(chat: i64, kind: MediaKind, name: String) -> Message {
        let random_id = rand::thread_rng().gen_range(1..i64::MAX);
        Message {
            id: -random_id,
            chat_id: chat,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0x52_88_c1,
            text: name,
            rich_text: None,
            detail: None,
            date: now(),
            outgoing: true,
            state: SendState::Sending,
            reply: None,
            media: Some(kind),
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            reactions: Vec::new(),
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
            random_id,
        }
    }

    fn upload_photo(&mut self, placeholder: Message, photo: crate::paste::Photo) {
        let chat = placeholder.chat_id;
        let caption = placeholder.text.clone();
        let random_id = placeholder.random_id;
        self.retry_media
            .insert(random_id, RetryMedia::Photo(photo.clone(), None));
        self.apply(Delta::MessageUpsert(placeholder));
        let client = Arc::clone(&self.client);
        let out = self.uploads_tx.clone();
        tokio::spawn(async move {
            let size = (photo.width, photo.height);
            let mut temporary = None;
            let result = async {
                let file = tokio::task::spawn_blocking(move || photo.write()).await??;
                let sent = client
                    .send_photo(chat, file.path.clone(), size, caption, random_id)
                    .await?;
                temporary = Some(file);
                Ok(sent)
            }
            .await;
            let _ = out.send(UploadOutcome {
                chat,
                random_id,
                result,
                temporary,
            });
        });
    }

    fn upload(&mut self, placeholder: Message, path: PathBuf) {
        let chat = placeholder.chat_id;
        let random_id = placeholder.random_id;
        self.retry_media
            .insert(random_id, RetryMedia::File(path.clone()));
        self.apply(Delta::MessageUpsert(placeholder));
        let client = Arc::clone(&self.client);
        let out = self.uploads_tx.clone();
        tokio::spawn(async move {
            let result = client.send_file(chat, path, random_id).await;
            let _ = out.send(UploadOutcome {
                temporary: None,
                chat,
                random_id,
                result,
            });
        });
    }

    fn finish_upload(&mut self, outcome: UploadOutcome) {
        if !self.state.messages.get(&outcome.chat).is_some_and(|rows| {
            rows.iter()
                .any(|row| row.random_id == outcome.random_id && row.state == SendState::Sending)
        }) {
            return;
        }
        match outcome.result {
            Ok(mut message) => {
                if message.state == SendState::Sending {
                    if let Some(RetryMedia::Photo(_, file)) =
                        self.retry_media.get_mut(&outcome.random_id)
                    {
                        *file = outcome.temporary;
                    }
                    return;
                }
                message.random_id = outcome.random_id;
                self.accept_send(message);
                self.apply(Delta::Toast("Attachment sent".into()));
            }
            Err(error) => {
                let failed = self.state.messages.get(&outcome.chat).and_then(|feed| {
                    feed.iter()
                        .find(|row| row.random_id == outcome.random_id)
                        .cloned()
                });
                if let Some(mut failed) = failed {
                    failed.state = SendState::Failed;
                    self.apply(Delta::MessageUpsert(failed));
                }
                self.report_error("Attachment failed", &error);
            }
        }
    }

    /// Refresh dialogs, folders and the open chat after dropped events.
    /// Missing position or last-message updates can leave any dialog stale.
    async fn recover_after_lag(&mut self) {
        match self.client.chats().await {
            Ok(chats) => {
                self.apply(Delta::Chats(chats.into_iter().take(DIALOG_CAP).collect()));
                self.publish_unread();
            }
            Err(error) => self.report_status_error(&error),
        }
        if let Ok(folders) = self.client.folders().await {
            self.apply(Delta::Folders(folders));
        }
        let Some(chat) = self.state.selected else {
            return;
        };
        match self.client.history(chat, i64::MAX, INITIAL_HISTORY).await {
            Ok(messages) if !messages.is_empty() => {
                let newest = messages.last().map(|message| message.id);
                self.apply(Delta::Messages {
                    chat_id: chat,
                    messages,
                    prepend: false,
                });
                self.preview_recent(chat);
                if let Some(message_id) = newest {
                    self.queue_read(chat, message_id);
                    self.remember_unread(chat);
                }
            }
            Ok(_) => {}
            Err(error) => self.report_status_error(&error),
        }
    }

    /// Advance the read cursor without blocking the worker loop.
    ///
    /// Targets are coalesced per chat: at most one request is in flight and a
    /// lower or equal target is never sent after a higher one.
    fn queue_read(&mut self, chat: i64, id: i64) {
        if let Some(next) = self.reads.push(chat, id) {
            self.spawn_read(chat, next, false);
        }
    }

    /// Save a chat's unread state when a read is queued, so a failed request
    /// can put the badge back exactly as it was.
    fn remember_unread(&mut self, chat: i64) {
        if let Some(row) = self.state.chats.iter().find(|row| row.id == chat) {
            self.read_restore
                .entry(chat)
                .or_insert((row.unread, row.unread_mark));
        }
    }

    /// Reconcile a finished read request with the badge.
    ///
    /// `ChatRead` is emitted only here, after the server confirmed the read,
    /// for any chat. A failure restores the saved badge and the queue retries
    /// the same target once; the snapshot is dropped only when no follow-up
    /// request remains, so a second failure leaves the badge restored.
    fn finish_read(&mut self, outcome: ReadOutcome) {
        tracing::debug!(
            chat_id = outcome.chat,
            message_id = outcome.id,
            ok = outcome.ok,
            "read request finished"
        );
        if outcome.ok {
            self.read_restore.remove(&outcome.chat);
            self.apply(Delta::ChatRead(outcome.chat));
            self.publish_unread();
            if let Some(id) = self.reads.finished(outcome.chat) {
                self.spawn_read(outcome.chat, id, false);
            }
            return;
        }
        if let Some((unread, unread_mark)) = self.read_restore.get(&outcome.chat).copied() {
            if let Some(mut found) = self
                .state
                .chats
                .iter()
                .find(|row| row.id == outcome.chat)
                .cloned()
            {
                found.unread = unread;
                found.unread_mark = unread_mark;
                self.apply(Delta::ChatUpsert(found));
                self.publish_unread();
            }
        }
        match self.reads.finish_failed(outcome.chat) {
            Some((id, is_retry)) => self.spawn_read(outcome.chat, id, is_retry),
            None => {
                self.read_restore.remove(&outcome.chat);
            }
        }
    }

    fn spawn_read(&self, chat: i64, id: i64, is_retry: bool) {
        let client = Arc::clone(&self.client);
        let done = self.reads_done_tx.clone();
        tokio::spawn(async move {
            let result = client.read(chat, id).await;
            if let Err(error) = &result {
                tracing::warn!(
                    chat_id = chat,
                    message_id = id,
                    retry = is_retry,
                    class = crate::td_live::error_class(error),
                    "could not mark the chat as read"
                );
            }
            let _ = done.send(ReadOutcome {
                chat,
                id,
                ok: result.is_ok(),
            });
        });
    }

    /// Patch one dialog row from a live event payload and publish it.
    /// Unknown chats are dropped: bootstrap/DialogPage/NewChat own
    /// row creation, events only refine rows that exist.
    fn patch_chat_row(&mut self, chat_id: i64, patch: impl FnOnce(&mut crate::model::Chat)) {
        if let Some(mut found) = self
            .state
            .chats
            .iter()
            .find(|row| row.id == chat_id)
            .cloned()
        {
            patch(&mut found);
            self.apply(Delta::ChatUpsert(found));
        }
    }

    async fn live_event(&mut self, event: LiveEvent) {
        let infer_dialog = matches!(&event, LiveEvent::NewMessage(_));
        match event {
            LiveEvent::Disconnected(error) => {
                self.apply(Delta::ProxyConnected(false));
                self.apply(Delta::Status(Status::Error(error)));
                if !self.state.proxies.is_empty() {
                    self.refresh_proxies().await;
                    self.recovery_pending = true;
                }
            }
            LiveEvent::Connecting => {
                self.apply(Delta::ProxyConnected(false));
                self.apply(Delta::Status(Status::Connecting));
            }
            LiveEvent::Connected => {
                self.apply(Delta::ProxyConnected(true));
                self.apply(Delta::Status(Status::Online));
            }
            LiveEvent::DialogPage(chats) => {
                let first = chats.first().map(|chat| chat.id);
                self.apply(Delta::ChatsAppend(chats));
                self.publish_unread();
                if self.state.selected.is_none() {
                    if let Some(id) = first {
                        self.select_chat(id).await;
                    }
                }
            }
            LiveEvent::NewMessage(message) | LiveEvent::FeedMessage(message) => {
                let mut message = message;
                resolve_reply(&self.state, &mut message);
                let chat = message.chat_id;
                let avatar_target = self
                    .state
                    .chats
                    .iter()
                    .find(|row| row.id == chat && row.kind == ChatKind::Group)
                    .filter(|_| !message.outgoing && message.sender_id > 0)
                    .map(|_| AvatarTarget::Sender(message.sender_id))
                    .filter(|target| match target {
                        AvatarTarget::Sender(id) => !self.state.sender_avatars.contains_key(id),
                        AvatarTarget::Chat(_) => false,
                    });
                self.apply(Delta::MessageUpsert(message.clone()));
                if self.state.selected == Some(chat) && message.needs_preview() {
                    self.spawn_media_requests(chat, vec![message.id]);
                }
                if let Some(mut found) = self
                    .state
                    .chats
                    .iter()
                    .find(|c| c.id == chat && infer_dialog)
                    .cloned()
                {
                    found.preview = match message.media {
                        Some(kind) => Preview::Media {
                            kind,
                            caption: message.text.clone(),
                        },
                        None => Preview::Text(message.text.clone()),
                    };
                    found.date = message.date;
                    // Order is the server's: the accompanying
                    // ChatPosition/ChatLastMessage events move the row
                    // (T20 redesign). Arrival order must never decide
                    // the sort — a sync burst would otherwise win.
                    if self.state.selected != Some(chat) && !message.outgoing {
                        found.unread = found.unread.saturating_add(1);
                    }
                    self.apply(Delta::ChatUpsert(found));
                    self.publish_unread();
                }
                if self.state.selected == Some(chat) && !message.outgoing {
                    self.queue_read(chat, message.id);
                    self.remember_unread(chat);
                }
                if let Some(target) = avatar_target {
                    self.spawn_avatar_requests(vec![target]);
                }
            }
            LiveEvent::Edited(mut message) => {
                resolve_reply(&self.state, &mut message);
                self.apply(Delta::MessageUpsert(message));
            }
            LiveEvent::MediaFailed {
                chat_id,
                message_id,
            } => self.preview_failed(chat_id, message_id),
            LiveEvent::MediaReady {
                chat_id,
                message_id,
                path,
                image,
            } => {
                if let Some(mut message) = self
                    .state
                    .messages
                    .get(&chat_id)
                    .and_then(|feed| feed.iter().find(|row| row.id == message_id))
                    .cloned()
                    .or_else(|| self.outgoing.get_mut(chat_id, message_id).cloned())
                {
                    if message.media == Some(MediaKind::Photo) && message.media_image.is_some() {
                        return;
                    }
                    message.media_path = Some(path.clone());
                    message.media_image = image;
                    if message.media_image.is_none()
                        && message.media.is_some_and(MediaKind::is_image)
                    {
                        if let Some(preview) = message.sticker_preview_mut() {
                            // TDLib already tried decoding this file. Stop retrying on scroll.
                            *preview = StickerPreview::Invalid;
                        } else if let Ok(pixels) = tg_core::tg::pixels::load(path, 720).await {
                            // Path-only adapters still owe the feed a verified raster.
                            message.media_image = Some(Arc::new(crate::model::RasterImage {
                                width: pixels.width,
                                height: pixels.height,
                                rgba: Arc::from(pixels.bytes),
                            }));
                        }
                    }
                    if message.media == Some(MediaKind::Photo) && message.media_image.is_none() {
                        self.preview_failed(chat_id, message_id);
                    } else {
                        self.apply(Delta::MessageUpsert(message));
                    }
                }
            }
            LiveEvent::FullPhotoReady {
                chat_id,
                message_id,
                image,
            } => self.apply(Delta::FullPhotoReady {
                chat_id,
                message_id,
                image,
            }),
            LiveEvent::FullPhotoFailed {
                chat_id,
                message_id,
                error,
            } => self.apply(Delta::FullPhotoFailed {
                chat_id,
                message_id,
                error,
            }),
            LiveEvent::AvatarReady { target, image } => {
                self.apply(Delta::AvatarReady { target, image });
            }
            LiveEvent::Deleted { scope, ids } => self.apply(Delta::MessagesRemoved { scope, ids }),
            LiveEvent::SendRegistered {
                chat_id,
                local_id,
                random_id,
            } => {
                self.register_local(chat_id, local_id, random_id);
            }
            LiveEvent::SendSucceeded(mut message) => {
                resolve_reply(&self.state, &mut message);
                self.accept_send(message);
            }
            LiveEvent::SendRemoved { chat_id, random_id } => {
                if let Some(id) = self.state.messages.get(&chat_id).and_then(|rows| {
                    rows.iter()
                        .find(|m| m.id < 0 && m.random_id == random_id)
                        .map(|m| m.id)
                }) {
                    self.retry_media.remove(&random_id);
                    self.apply(Delta::MessagesRemoved {
                        scope: DeleteScope::Chat(chat_id),
                        ids: vec![id],
                    });
                }
            }
            LiveEvent::Acknowledged {
                random_id,
                id,
                date,
            } => {
                let found = self
                    .state
                    .messages
                    .values()
                    .flatten()
                    .find(|m| m.random_id == random_id)
                    .cloned();
                if let Some(mut message) = found {
                    message.id = id;
                    message.date = date;
                    self.accept_send(message);
                } else {
                    self.retry_media.remove(&random_id);
                }
            }
            LiveEvent::ChatUpsert(chat) | LiveEvent::NewChat(chat) => {
                self.apply(Delta::ChatUpsert(chat))
            }
            LiveEvent::ChatPosition(patch) => {
                let chat_id = patch.chat_id;
                self.patch_chat_row(chat_id, |row| {
                    crate::state::apply_position(row, &patch);
                });
            }
            LiveEvent::ChatLastMessage {
                chat_id,
                preview,
                date,
                preview_outgoing,
                positions,
            } => {
                self.patch_chat_row(chat_id, |row| {
                    row.preview = preview;
                    row.date = date;
                    row.preview_outgoing = preview_outgoing;
                    for position in &positions {
                        crate::state::apply_position(row, position);
                    }
                });
            }
            LiveEvent::ChatReadInbox {
                chat_id,
                unread_count,
            } => {
                self.patch_chat_row(chat_id, |row| {
                    row.unread = unread_count;
                });
                self.publish_unread();
            }
            LiveEvent::ChatListMembership {
                chat_id,
                list,
                added,
            } => {
                self.patch_chat_row(chat_id, |row| {
                    crate::state::apply_list_membership(row, list, added);
                });
            }
            LiveEvent::Resync => self.recover_after_lag().await,
            LiveEvent::Folders(folders) => self.apply(Delta::Folders(folders)),
            LiveEvent::SendFailed {
                random_id,
                code,
                error,
            } => {
                if let Some(RetryMedia::Photo(_, file)) = self.retry_media.get_mut(&random_id) {
                    *file = None;
                }
                let found = self
                    .state
                    .messages
                    .values()
                    .flatten()
                    .find(|m| m.random_id == random_id)
                    .cloned();
                if let Some(mut message) = found {
                    message.state = SendState::Failed;
                    self.apply(Delta::MessageUpsert(message));
                }
                if code != 406 {
                    self.report_error("Send failed", &anyhow::anyhow!(error));
                }
            }
            LiveEvent::Typing { chat_id, name } => {
                if self.state.selected == Some(chat_id) && self.state.typing.as_ref() != Some(&name)
                {
                    self.apply(Delta::Typing(Some(name)));
                }
            }
            LiveEvent::Read { chat_id, id } => {
                self.outgoing.mark_read(chat_id, id);
                let changed_messages = {
                    let Some(feed) = self.state.messages.get_mut(&chat_id) else {
                        return;
                    };
                    let mut changed = false;
                    for message in feed.iter_mut().filter(|row| {
                        row.outgoing && row.id > 0 && row.id <= id && row.state == SendState::Sent
                    }) {
                        message.state = SendState::Read;
                        changed = true;
                    }
                    changed.then(|| feed.clone())
                };
                if let Some(messages) = changed_messages {
                    self.apply(Delta::Messages {
                        chat_id,
                        messages,
                        prepend: false,
                    });
                }
            }
            LiveEvent::Presence { chat_id, online } => {
                if let Some(mut found) = self.state.chats.iter().find(|c| c.id == chat_id).cloned()
                {
                    found.online = online;
                    self.apply(Delta::ChatUpsert(found));
                }
            }
            LiveEvent::Reactions {
                chat_id,
                message_id,
                reactions,
            } => self.apply(Delta::Reactions {
                chat_id,
                message_id,
                reactions,
            }),
            LiveEvent::MessageViews {
                chat_id,
                message_id,
                views,
            } => self.apply(Delta::MessageViews {
                chat_id,
                message_id,
                views,
            }),
        }
    }

    fn preview_recent(&mut self, chat: i64) {
        let ids = self
            .state
            .open_messages()
            .iter()
            .rev()
            .filter(|row| row.needs_preview())
            .take(PREVIEW_PREFETCH)
            .map(|row| row.id)
            .collect();
        self.spawn_media_requests(chat, ids);
    }

    fn download_attachment(&mut self, chat: i64, id: i64) {
        if self.state.selected != Some(chat)
            || id <= 0
            || matches!(self.state.media_loads.get(&id), Some(MediaLoad::Loading(_)))
            || !self.state.open_messages().iter().any(|row| {
                row.id == id
                    && row.media.is_some_and(|kind| !kind.has_inline_preview())
                    && row.media_path.is_none()
            })
        {
            return;
        }
        self.apply(Delta::MediaLoads {
            chat_id: chat,
            ids: vec![id],
            status: MediaLoad::Loading(std::time::Instant::now()),
        });
        let client = Arc::clone(&self.client);
        tokio::spawn(async move {
            if let Err(error) = client.request_attachment(chat, id).await {
                tracing::warn!(
                    class = crate::td_live::error_class(&error),
                    "attachment download failed"
                );
            }
        });
    }

    /// Queue visible-media previews on a background task. Awaiting
    /// this inline froze the serial worker (and every live event
    /// behind it) on one slow request; completions still arrive
    /// chat-scoped (`MediaReady` carries chat/message ids), so a late
    /// result can only land in its own chat's feed.
    fn spawn_media_requests(&mut self, chat: i64, message_ids: Vec<i64>) {
        self.request_previews(chat, message_ids, false);
    }

    fn preview_failed(&mut self, chat_id: i64, id: i64) {
        if self.state.selected == Some(chat_id)
            && matches!(self.state.media_loads.get(&id), Some(MediaLoad::Loading(_)))
        {
            self.apply(Delta::MediaLoads {
                chat_id,
                ids: vec![id],
                status: MediaLoad::Failed,
            });
        }
    }

    fn expire_previews(&mut self) {
        let Some(chat_id) = self.state.selected else {
            return;
        };
        let ids: Vec<_> = self
            .state
            .media_loads
            .iter()
            .filter_map(|(&id, status)| {
                let MediaLoad::Loading(start) = status else {
                    return None;
                };
                // Large, explicitly requested files can still be transferring after 30 s.
                let timeout = if self
                    .state
                    .open_messages()
                    .iter()
                    .any(|row| row.id == id && row.media == Some(MediaKind::Photo))
                {
                    30
                } else {
                    30 * 60
                };
                (start.elapsed().as_secs() >= timeout).then_some(id)
            })
            .collect();
        if !ids.is_empty() {
            self.apply(Delta::MediaLoads {
                chat_id,
                ids,
                status: MediaLoad::Failed,
            });
        }
    }

    fn request_previews(&mut self, chat: i64, mut message_ids: Vec<i64>, manual: bool) {
        if self.state.selected != Some(chat) {
            return;
        }
        let local_only = !manual && !self.state.settings.auto_download_media;
        let mut photos = Vec::new();
        message_ids.truncate(32);
        message_ids.retain(|id| {
            let Some(row) = self
                .state
                .open_messages()
                .iter()
                .find(|row| row.id == *id)
                // A server copy can arrive before the send is acknowledged.
                .or_else(|| {
                    if local_only {
                        None
                    } else {
                        self.outgoing.get_mut(chat, *id).map(|row| &*row)
                    }
                })
                .filter(|row| row.needs_preview())
            else {
                return false;
            };
            if row.media != Some(MediaKind::Photo) {
                return true;
            }
            if (local_only && row.media_path.is_none()) || photos.contains(id) {
                return false;
            }
            match self.state.media_loads.get(id) {
                Some(MediaLoad::Loading(_)) => return false,
                Some(MediaLoad::Failed) if !manual => return false,
                _ => photos.push(*id),
            }
            true
        });
        if !photos.is_empty() {
            self.apply(Delta::MediaLoads {
                chat_id: chat,
                ids: photos,
                status: MediaLoad::Loading(std::time::Instant::now()),
            });
        }
        if local_only {
            self.queue_cached_previews(&message_ids);
        }
        if local_only || message_ids.is_empty() {
            return;
        }
        let client = Arc::clone(&self.client);
        let out = self.out.clone();
        tokio::spawn(async move {
            if let Err(error) = client.request_media(chat, message_ids).await {
                tracing::warn!(
                    class = crate::td_live::error_class(&error),
                    "could not queue visible media"
                );
                if !is_ignored_error(&error) {
                    let _ = out.send(Delta::Toast(format!(
                        "Media request failed: {}",
                        sanitized(&error)
                    )));
                }
            }
        });
    }

    fn queue_cached_previews(&mut self, ids: &[i64]) {
        let rows = self.state.open_messages();
        for id in ids {
            let Some(row) = rows.iter().find(|row| {
                row.id == *id
                    && matches!(row.media, Some(MediaKind::Sticker | MediaKind::Photo))
                    && row.media_pending()
            }) else {
                continue;
            };
            let Some(path) = &row.media_path else {
                continue;
            };
            if let Some((_, targets)) = self.cached_previews.iter_mut().find(|(p, _)| p == path) {
                if targets.len() < HISTORY_CAP && !targets.contains(id) {
                    targets.push(row.id);
                }
            } else if self.cached_previews.len() < HISTORY_CAP {
                self.cached_previews.push_back((path.clone(), vec![row.id]));
            }
        }
    }

    fn finish_cached_preview(&mut self, result: anyhow::Result<tg_core::tg::pixels::Pixels>) {
        let Some((path, ids)) = self.cached_previews.pop_front() else {
            return;
        };
        let missing = result.as_ref().is_err_and(|error| {
            error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
        });
        let image = result.ok().map(|pixels| {
            Arc::new(RasterImage {
                width: pixels.width,
                height: pixels.height,
                rgba: Arc::from(pixels.bytes),
            })
        });
        for id in ids {
            let Some(mut row) = self
                .state
                .open_messages()
                .iter()
                .find(|row| {
                    row.id == id
                        && matches!(row.media, Some(MediaKind::Sticker | MediaKind::Photo))
                        && row.media_pending()
                        && row.media_path.as_ref() == Some(&path)
                })
                .cloned()
            else {
                continue;
            };
            if row.media == Some(MediaKind::Photo) && image.is_none() {
                self.preview_failed(row.chat_id, id);
            }
            if missing {
                // Eviction since the history snapshot: allow a later download.
                row.media_path = None;
            } else if image.is_none() {
                if let Some(preview) = row.sticker_preview_mut() {
                    *preview = StickerPreview::Invalid;
                }
            } else {
                row.media_image.clone_from(&image);
            }
            self.apply(Delta::MessageUpsert(row));
        }
    }

    /// Queue avatar downloads on a background task (see
    /// `spawn_media_requests`). avatar results are target-scoped, so
    /// a late completion only fills its own cache entry.
    fn spawn_avatar_requests(&self, targets: Vec<AvatarTarget>) {
        let targets = valid_avatar_targets(targets);
        if targets.is_empty() {
            return;
        }
        let client = Arc::clone(&self.client);
        tokio::spawn(async move {
            if let Err(error) = client.request_avatars(targets).await {
                tracing::warn!(
                    class = crate::td_live::error_class(&error),
                    "could not queue visible avatars"
                );
            }
        });
    }
}

fn resolve_reply(state: &State, message: &mut Message) {
    let Some(reply) = &mut message.reply else {
        return;
    };
    if let Some(target) = state
        .messages
        .get(&message.chat_id)
        .and_then(|feed| feed.iter().find(|row| row.id == reply.id))
    {
        *reply = crate::model::Reply::from_message(target);
    }
}

/// Keep only targets the client can resolve: `Sender` must be a real user id.
/// Channel/chat senders carry a negative chat id, which `get_user` rejects
/// with 400. `Chat` targets legitimately hold negative chat ids.
fn valid_avatar_targets(targets: Vec<AvatarTarget>) -> Vec<AvatarTarget> {
    targets
        .into_iter()
        .filter(|target| match target {
            AvatarTarget::Chat(_) => true,
            AvatarTarget::Sender(id) => *id > 0,
        })
        .collect()
}

fn group_sender_avatar_targets(
    messages: &[Message],
    chat_id: i64,
    chat_kind: Option<ChatKind>,
    cached: &HashMap<i64, Arc<RasterImage>>,
) -> Vec<AvatarTarget> {
    if chat_kind != Some(ChatKind::Group) {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    messages
        .iter()
        .rev()
        .filter(|message| {
            !message.outgoing && message.sender_id > 0 && message.sender_id != chat_id
        })
        .filter(|message| !cached.contains_key(&message.sender_id))
        .filter_map(|message| {
            seen.insert(message.sender_id)
                .then_some(AvatarTarget::Sender(message.sender_id))
        })
        .take(32)
        .collect()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockTg;

    #[tokio::test]
    async fn retry_keeps_upload_route() {
        let mock = MockTg::new();
        mock.fail_uploads();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker
            .handle(UserAction::Attach {
                chat: 10,
                path: "photo.jpg".into(),
            })
            .await;
        let outcome = worker.uploads.recv().await.unwrap();
        worker.finish_upload(outcome);
        let row = &worker.state.messages[&10][0];
        assert_eq!(row.state, SendState::Failed);
        let id = row.id;
        worker.handle(UserAction::Retry { chat: 10, id }).await;
        tokio::select! {
            _ = worker.uploads.recv() => (),
            text = worker.sends.recv() => panic!("text route received {:?}", text.unwrap().message.text),
            () = tokio::time::sleep(std::time::Duration::from_secs(2)) => panic!("no retry"),
        }
    }

    #[tokio::test]
    async fn early_failure_is_final() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.send_to(10, "fixture".into(), None);
        let outcome = worker.sends.recv().await.unwrap();
        worker
            .live_event(LiveEvent::SendFailed {
                random_id: outcome.message.random_id,
                code: 400,
                error: "fixture".into(),
            })
            .await;
        assert_eq!(worker.state.messages[&10][0].state, SendState::Failed);
        worker.finish_send(outcome);
        assert_eq!(worker.state.messages[&10][0].state, SendState::Failed);
    }

    #[tokio::test]
    async fn storage_limit_before_bootstrap() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        let limit = crate::persist::StorageLimit::Gib5;
        worker.handle(UserAction::SetStorageLimit(limit)).await;
        worker.bootstrap().await;
        worker.storage_tick(worker.storage.periodic.expect("armed"));
        let outcome = worker.storage.jobs.join_next().await.expect("startup");
        worker.finish_storage(outcome, tokio::time::Instant::now());
        assert_eq!(mock.optimize_calls(), [limit]);
    }

    fn unread_of(worker: &Worker<MockTg>, chat: i64) -> Option<u32> {
        worker
            .state
            .chats
            .iter()
            .find(|row| row.id == chat)
            .map(|row| row.unread)
    }

    /// Media requests run on background tasks now; poll briefly for
    /// the mock to record them instead of assuming inline completion.
    async fn wait_for_media_requests(mock: &MockTg, expected: &[(i64, Vec<i64>)]) {
        for _ in 0..200 {
            if mock.media_requests() == expected {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(mock.media_requests(), expected.to_vec());
    }

    fn drain(deltas: &mut mpsc::UnboundedReceiver<Delta>) -> Vec<Delta> {
        let mut drained = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            drained.push(delta);
        }
        drained
    }

    #[tokio::test]
    async fn incoming_message_increments_unread_only_in_a_different_chat() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        worker.state.apply(Delta::Chats(vec![crate::model::Chat {
            id: 10,
            title: "Ada".into(),
            kind: crate::model::ChatKind::Private,
            private_user_id: None,
            is_contact: false,
            is_bot: false,
            initials: "A".into(),
            color: 0x52_88_c1,
            avatar: None,
            preview: Preview::Text(String::new()),
            preview_outgoing: false,
            preview_read: false,
            verified: false,
            date: 0,
            unread: 0,
            pinned: false,
            order: 0,
            muted: false,
            archived: false,
            unread_mark: false,
            online: false,
            draft: String::new(),
            folders: vec![0],
            server_folders: Vec::new(),
            has_photo: true,
        }]));
        worker.state.apply(Delta::Selected(Some(11)));
        worker
            .live_event(LiveEvent::NewMessage(Message {
                id: 1,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0x52_88_c1,
                text: "hello".into(),
                rich_text: None,
                detail: None,
                date: 1,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_dimensions: None,
                media_path: None,
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                media_duration: 0,
                author_signature: String::new(),
                reactions: Vec::new(),
            }))
            .await;
        assert_eq!(worker.state.chats[0].unread, 1);
        assert_eq!(worker.state.unread_total, 1);
    }

    #[tokio::test]
    async fn incoming_message_in_the_open_chat_clears_the_badge_on_confirmation() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let row = crate::model::Chat {
            id: 10,
            title: "Ada".into(),
            kind: crate::model::ChatKind::Private,
            private_user_id: None,
            is_contact: false,
            is_bot: false,
            initials: "A".into(),
            color: 0x52_88_c1,
            avatar: None,
            preview: Preview::Text(String::new()),
            preview_outgoing: false,
            preview_read: false,
            verified: false,
            date: 0,
            unread: 3,
            pinned: false,
            order: 0,
            muted: false,
            archived: false,
            unread_mark: true,
            online: false,
            draft: String::new(),
            folders: vec![0],
            server_folders: Vec::new(),
            has_photo: true,
        };
        worker.state.apply(Delta::Chats(vec![row]));
        worker.state.apply(Delta::Selected(Some(10)));
        worker
            .live_event(LiveEvent::NewMessage(Message {
                id: 1,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0x52_88_c1,
                text: "hello".into(),
                rich_text: None,
                detail: None,
                date: 1,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_dimensions: None,
                media_path: None,
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                media_duration: 0,
                author_signature: String::new(),
                reactions: Vec::new(),
            }))
            .await;
        // The badge stays until the server confirms the read.
        assert_eq!(worker.state.chats[0].unread, 3);
        let outcome = worker.reads_done.recv().await.expect("read outcome");
        assert!(outcome.ok);
        worker.finish_read(outcome);
        assert_eq!(worker.state.chats[0].unread, 0);
        assert!(!worker.state.chats[0].unread_mark);
        assert_eq!(worker.state.unread_total, 0);
    }

    #[tokio::test]
    async fn a_live_views_event_updates_the_loaded_row() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        worker.state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![Message {
                id: 5,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0x52_88_c1,
                text: "post".into(),
                rich_text: None,
                detail: None,
                date: 1,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_dimensions: None,
                media_path: None,
                media_image: None,
                edited: false,
                random_id: 0,
                views: 3,
                media_duration: 0,
                author_signature: String::new(),
                reactions: Vec::new(),
            }],
            prepend: false,
        });

        worker
            .live_event(LiveEvent::MessageViews {
                chat_id: 10,
                message_id: 5,
                views: 128,
            })
            .await;

        assert_eq!(worker.state.messages[&10][0].views, 128);
        let mut saw_delta = false;
        while let Ok(delta) = deltas.try_recv() {
            if matches!(
                delta,
                Delta::MessageViews {
                    chat_id: 10,
                    message_id: 5,
                    views: 128
                }
            ) {
                saw_delta = true;
            }
        }
        assert!(saw_delta, "the UI must be told about the new count");
    }

    #[tokio::test]
    async fn media_ready_decodes_a_preview_raster_for_image_kinds() {
        const TINY_PNG: [u8; 74] = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2,
            8, 6, 0, 0, 0, 114, 182, 13, 36, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 240, 31, 132, 25, 96, 12, 0, 71, 202, 7, 249, 103, 89, 110, 183, 0, 0, 0, 0, 73,
            69, 78, 68, 174, 66, 96, 130,
        ];
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let mut seeded = Message {
            id: 7,
            chat_id: 10,
            sender_id: 2,
            sender_name: "Ada".into(),
            sender_color: 0x52_88_c1,
            text: String::new(),
            rich_text: None,
            detail: None,
            date: 1,
            outgoing: false,
            state: SendState::Sent,
            reply: None,
            media: Some(crate::model::MediaKind::Photo),
            media_duration: 0,
            media_dimensions: Some((2, 2)),
            media_path: None,
            media_image: None,
            edited: false,
            random_id: 0,
            views: 0,
            author_signature: String::new(),
            reactions: Vec::new(),
        };
        worker.state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![seeded.clone()],
            prepend: false,
        });

        let good = std::env::temp_dir().join("tg-rs-worker-test-good.png");
        std::fs::write(&good, TINY_PNG).expect("write fixture png");
        worker
            .live_event(LiveEvent::MediaReady {
                chat_id: 10,
                message_id: 7,
                path: good.clone(),
                image: None,
            })
            .await;
        let _ = std::fs::remove_file(&good);
        let row = &worker.state.messages[&10][0];
        let raster = row.media_image.as_ref().expect("preview decoded");
        assert_eq!((raster.width, raster.height), (2, 2));
        assert!(!row.media_pending());

        // A corrupt file leaves the row pending instead of panicking.
        seeded.media_image = None;
        worker.state.apply(Delta::MessageUpsert(seeded));
        let bad = std::env::temp_dir().join("tg-rs-worker-test-bad.png");
        std::fs::write(&bad, b"not a png").expect("write corrupt fixture");
        worker
            .live_event(LiveEvent::MediaReady {
                chat_id: 10,
                message_id: 7,
                path: bad.clone(),
                image: None,
            })
            .await;
        let _ = std::fs::remove_file(&bad);
        assert!(worker.state.messages[&10][0].media_image.is_none());
    }

    // A lossless 2x1 WebP with one transparent and one opaque pixel.
    const WEBP: &[u8] = &[
        82, 73, 70, 70, 32, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 19, 0, 0, 0, 47, 1, 0, 0, 16,
        15, 48, 138, 243, 60, 7, 243, 31, 240, 168, 64, 68, 255, 3, 0,
    ];

    #[tokio::test]
    async fn expired_photos_can_retry_and_leave_no_status_after_paging() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(10)));
        let mut photo = message(7, 10, 2, false);
        photo.media = Some(MediaKind::Photo);
        worker.apply(Delta::MessageUpsert(photo));
        worker.apply(Delta::MediaLoads {
            chat_id: 10,
            ids: vec![7],
            status: MediaLoad::Loading(
                std::time::Instant::now() - std::time::Duration::from_secs(31),
            ),
        });
        worker.expire_previews();
        assert_eq!(worker.state.media_loads[&7], MediaLoad::Failed);
        worker.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![message(9, 10, 2, false)],
            prepend: false,
        });
        assert!(worker.state.media_loads.is_empty());
    }

    #[tokio::test]
    async fn enabling_previews_restarts_the_open_chat_without_downloading_attachments() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
        worker.select_chat(10).await;
        assert!(worker.state.media_loads.is_empty());
        worker.handle(UserAction::SetAutoDownloadMedia(true)).await;
        assert!(matches!(
            worker.state.media_loads.get(&4),
            Some(MediaLoad::Loading(_))
        ));
        wait_for_media_requests(&mock, &[(10, vec![4])]).await;
    }

    #[tokio::test]
    async fn explicit_attachment_download_retries_and_never_opens_a_local_file() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(13)));
        worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
        let mut file = message(1, 13, 2, false);
        file.media = Some(MediaKind::File);
        worker.apply(Delta::MessageUpsert(file));
        let click = UserAction::DownloadAttachment {
            chat: 13,
            message_id: 1,
        };
        worker.handle(click.clone()).await;
        worker.handle(click.clone()).await;
        wait_for_media_requests(&mock, &[(13, vec![1])]).await;
        worker.apply(Delta::MediaLoads {
            chat_id: 13,
            ids: vec![1],
            status: MediaLoad::Loading(
                std::time::Instant::now() - std::time::Duration::from_secs(31),
            ),
        });
        worker.expire_previews();
        assert!(matches!(
            worker.state.media_loads[&1],
            MediaLoad::Loading(_)
        ));
        worker
            .live_event(LiveEvent::MediaFailed {
                chat_id: 13,
                message_id: 1,
            })
            .await;
        worker.handle(click.clone()).await;
        wait_for_media_requests(&mock, &[(13, vec![1]), (13, vec![1])]).await;
        worker
            .live_event(LiveEvent::MediaReady {
                chat_id: 13,
                message_id: 1,
                path: "sample.pdf".into(),
                image: None,
            })
            .await;
        assert!(worker.state.media_loads.is_empty());
        worker.handle(click.clone()).await;
        worker.apply(Delta::Selected(Some(10)));
        worker.handle(click).await;
        tokio::task::yield_now().await;
        assert_eq!(mock.media_requests().len(), 2);
    }

    #[tokio::test]
    async fn attachments_never_use_the_automatic_preview_queue() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        let rows = [
            MediaKind::Photo,
            MediaKind::File,
            MediaKind::Video,
            MediaKind::Audio,
            MediaKind::Voice,
            MediaKind::VideoNote,
            MediaKind::Gif,
            MediaKind::File,
            MediaKind::File,
        ]
        .into_iter()
        .zip(1..)
        .map(|(kind, id)| {
            let mut row = message(id, 13, 2, false);
            row.media = Some(kind);
            row
        })
        .collect();
        mock.replace_history(13, rows);
        worker.select_chat(13).await;
        worker
            .handle(UserAction::RequestMedia {
                chat: 13,
                message_ids: (1..=10).collect(),
            })
            .await;
        let mut incoming = message(10, 13, 2, false);
        incoming.media = Some(MediaKind::File);
        worker.live_event(LiveEvent::NewMessage(incoming)).await;
        tokio::task::yield_now().await;
        assert_eq!(mock.media_requests(), [(13, vec![1])]);
    }

    #[tokio::test]
    async fn paging_photos_limits_prefetch_to_fit_the_preview_budget() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(13)));
        let rows = (1..=40)
            .map(|id| {
                let mut m = message(id, 13, 2, false);
                m.media = Some(MediaKind::Photo);
                m
            })
            .collect();
        mock.replace_history(13, rows);
        worker.load_older(13).await;
        assert_eq!(worker.state.media_loads.len(), 8);
        wait_for_media_requests(&mock, &[(13, (33..=40).rev().collect())]).await;
    }

    #[tokio::test]
    async fn preview_budget_evicts_cold_pixels_in_both_snapshots_and_allows_reload() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        let mut ui = State::new();
        worker.apply(Delta::Selected(Some(13)));
        let photo = |id| {
            let mut m = message(id, 13, 2, false);
            m.media = Some(MediaKind::Photo);
            m.media_dimensions = Some((512, 512));
            m.media_path = Some("cached.webp".into());
            m.media_image = Some(Arc::new(RasterImage {
                width: 512,
                height: 512,
                rgba: vec![1; 1024 * 1024].into(),
            }));
            m
        };
        let mut rows: Vec<_> = (1..=40).map(photo).collect();
        let mut shared = rows[2].clone();
        shared.id = 41;
        rows.push(shared);
        let cold = Arc::downgrade(rows[1].media_image.as_ref().unwrap());
        worker.apply(Delta::Messages {
            chat_id: 13,
            messages: rows,
            prepend: false,
        });
        assert!(worker
            .state
            .open_messages()
            .iter()
            .all(|m| m.media_image.is_some()));
        worker
            .handle(UserAction::RequestMedia {
                chat: 13,
                message_ids: vec![1],
            })
            .await;
        worker.apply(Delta::MessageUpsert(photo(42)));
        for delta in drain(&mut deltas) {
            ui.apply(delta);
        }
        for state in [&worker.state, &ui] {
            let feed = state.open_messages();
            assert_eq!(feed.len(), 42);
            assert!(feed[0].media_image.is_some());
            assert!(
                feed[1].needs_preview(),
                "least recently seen preview was retained"
            );
            assert!(feed[1].media_path.is_some());
            assert!(feed[2].media_image.is_some() && feed[40].media_image.is_some());
        }
        assert!(cold.upgrade().is_none());
        worker
            .handle(UserAction::RequestMedia {
                chat: 13,
                message_ids: vec![2],
            })
            .await;
        wait_for_media_requests(&mock, &[(13, vec![2])]).await;
        let mut other = photo(2);
        other.chat_id = 10;
        worker.apply(Delta::MessagesAppend {
            chat_id: 10,
            messages: vec![other],
        });
        for delta in drain(&mut deltas) {
            ui.apply(delta);
        }
        assert!(ui.preview_revision() > 1);
        assert!(ui.messages[&10][0].media_image.is_some());
        assert!(ui.open_messages()[1].media_image.is_none());
        assert!(ui.open_messages()[3].media_image.is_none());
        let mut local = photo(-1);
        local.state = SendState::Failed;
        worker.apply(Delta::MessageUpsert(local));
        worker.apply(Delta::MessageUpsert(photo(43)));
        assert!(worker
            .state
            .open_messages()
            .last()
            .unwrap()
            .media_image
            .is_some());
    }

    #[tokio::test]
    async fn resynced_photo_starts_without_scroll_and_deduplicates_visibility() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(13)));
        let mut photo = message(7, 13, 2, false);
        photo.media = Some(MediaKind::Photo);
        mock.replace_history(13, vec![photo]);
        worker.live_event(LiveEvent::Resync).await;
        let mut ui = State::new();
        for delta in drain(&mut deltas) {
            ui.apply(delta);
        }
        assert_eq!(ui.open_messages()[0].media, Some(MediaKind::Photo));
        assert!(
            matches!(ui.media_loads.get(&7), Some(MediaLoad::Loading(_))),
            "idle photo after history replacement"
        );
        worker
            .handle(UserAction::RequestMedia {
                chat: 13,
                message_ids: vec![7],
            })
            .await;
        wait_for_media_requests(&mock, &[(13, vec![7])]).await;
    }

    #[tokio::test]
    async fn jumping_to_a_cached_page_starts_the_target_photo_without_scroll() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        let mut photo = message(7, 13, 2, false);
        photo.media = Some(MediaKind::Photo);
        worker.apply(Delta::MessageUpsert(photo));
        worker.apply(Delta::Selected(Some(10)));
        worker.handle(UserAction::JumpTo { chat: 13, id: 7 }).await;
        assert_eq!(worker.state.selected, Some(13));
        assert!(
            matches!(
                worker.state.media_loads.get(&7),
                Some(MediaLoad::Loading(_))
            ),
            "idle photo after jump"
        );
        wait_for_media_requests(&mock, &[(13, vec![7])]).await;
    }

    #[tokio::test]
    async fn inline_photo_retry_is_explicit_scoped_and_deduplicated() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(10)));
        worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
        let mut photo = message(7, 10, 2, false);
        photo.media = Some(MediaKind::Photo);
        worker.apply(Delta::MessageUpsert(photo));
        worker.spawn_media_requests(10, vec![7]);
        assert!(worker.state.media_loads.is_empty());
        for _ in 0..2 {
            worker
                .handle(UserAction::LoadPhotoPreview {
                    chat: 10,
                    message_id: 7,
                })
                .await;
        }
        wait_for_media_requests(&mock, &[(10, vec![7])]).await;
        assert!(matches!(
            worker.state.media_loads[&7],
            MediaLoad::Loading(_)
        ));
        worker
            .live_event(LiveEvent::MediaFailed {
                chat_id: 10,
                message_id: 7,
            })
            .await;
        assert_eq!(worker.state.media_loads[&7], MediaLoad::Failed);
        worker
            .handle(UserAction::LoadPhotoPreview {
                chat: 10,
                message_id: 7,
            })
            .await;
        wait_for_media_requests(&mock, &[(10, vec![7]), (10, vec![7])]).await;
        worker
            .live_event(LiveEvent::MediaReady {
                chat_id: 10,
                message_id: 7,
                path: "preview.jpg".into(),
                image: Some(Arc::new(RasterImage {
                    width: 1,
                    height: 1,
                    rgba: Arc::from([0, 0, 0, 255]),
                })),
            })
            .await;
        assert!(worker.state.media_loads.is_empty());
        worker.apply(Delta::Selected(Some(11)));
        worker
            .handle(UserAction::LoadPhotoPreview {
                chat: 10,
                message_id: 7,
            })
            .await;
        tokio::task::yield_now().await;
        assert_eq!(mock.media_requests().len(), 2);
    }

    #[tokio::test]
    async fn cached_photo_without_auto_download_renders_independently_of_full_view() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.state.apply(Delta::Selected(Some(10)));
        worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
        let path = std::env::temp_dir().join(format!("tg-photo-{}.webp", std::process::id()));
        std::fs::write(&path, WEBP).expect("cached photo");
        let mut photo = message(7, 10, 2, false);
        photo.media = Some(MediaKind::Photo);
        photo.media_path = Some(path.clone());
        worker.state.apply(Delta::MessageUpsert(photo));
        worker
            .handle(UserAction::RequestMedia {
                chat: 10,
                message_ids: vec![7, 7],
            })
            .await;
        let pixels = tg_core::tg::pixels::load(path.clone(), 1440)
            .await
            .expect("viewer decode");
        worker
            .live_event(LiveEvent::FullPhotoReady {
                chat_id: 10,
                message_id: 7,
                image: Arc::new(RasterImage {
                    width: pixels.width,
                    height: pixels.height,
                    rgba: Arc::from(pixels.bytes),
                }),
            })
            .await;
        assert!(std::iter::from_fn(|| deltas.try_recv().ok())
            .any(|d| matches!(d, Delta::FullPhotoReady { .. })));
        let preview = tg_core::tg::pixels::load(path.clone(), 720).await;
        let _ = std::fs::remove_file(path);
        worker.finish_cached_preview(preview);
        assert!(
            worker.state.open_messages()[0].media_image.is_some(),
            "viewer works but cached inline photo missing"
        );
        assert!(mock.media_requests().is_empty());
    }

    #[tokio::test]
    async fn cached_sticker_renders_without_auto_download() {
        let mock = MockTg::new();
        let (tx, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.state.apply(Delta::Selected(Some(10)));
        worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
        let path =
            std::env::temp_dir().join(format!("tg-cached-sticker-{}.webp", std::process::id()));
        std::fs::write(&path, WEBP).expect("write cached sticker");
        for id in [1, 2, 3] {
            let mut row = message(id, 10, 2, false);
            row.media = Some(MediaKind::Sticker);
            row.detail = Some(Arc::new(MessageDetail::Sticker {
                emoji: "🐱".into(),
                preview: StickerPreview::Available,
            }));
            row.media_path = (id != 2).then(|| path.clone());
            assert!(row.media_pending());
            worker.state.apply(Delta::MessageUpsert(row));
        }
        tx.send(UserAction::RequestMedia {
            chat: 10,
            message_ids: vec![1, 2, 3, 1],
        })
        .unwrap();
        let task = tokio::spawn(async move {
            worker.run().await;
            worker
        });
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            let mut images = Vec::new();
            while let Some(delta) = deltas.recv().await {
                if let Delta::MessageUpsert(row) = delta {
                    images.push(row.media_image.expect("decoded sticker"));
                    if images.len() == 2 {
                        break;
                    }
                }
            }
            images
        })
        .await;
        drop(tx);
        let worker = task.await.unwrap();
        let _ = std::fs::remove_file(path);
        let images = result.expect("cached sticker never reached the feed");
        let image = &images[0];
        assert!(Arc::ptr_eq(image, &images[1]));
        assert_eq!((image.rgba[3], image.rgba[7]), (0, 255));
        assert!(worker.state.open_messages()[1].media_pending());
        assert!(mock.media_requests().is_empty());
    }

    #[tokio::test]
    async fn cached_stickers_discard_stale_results_and_distinguish_eviction_from_corruption() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.state.apply(Delta::Selected(Some(10)));
        worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
        let mut row = message(1, 10, 2, false);
        row.media = Some(MediaKind::Sticker);
        row.media_path = Some("old.webp".into());
        row.detail = Some(Arc::new(MessageDetail::Sticker {
            emoji: "🐱".into(),
            preview: StickerPreview::Available,
        }));
        worker.state.apply(Delta::MessageUpsert(row.clone()));
        worker.spawn_media_requests(10, vec![1]);
        row.media_path = Some("new.webp".into());
        worker.state.apply(Delta::MessageUpsert(row.clone()));
        worker.finish_cached_preview(Err(anyhow::anyhow!("stale")));
        assert!(drain(&mut deltas).is_empty());

        worker.spawn_media_requests(10, vec![1]);
        worker.finish_cached_preview(Err(
            std::io::Error::from(std::io::ErrorKind::NotFound).into()
        ));
        assert!(worker.state.open_messages()[0].media_path.is_none());
        assert!(worker.state.open_messages()[0].media_pending());

        worker.state.apply(Delta::MessageUpsert(row.clone()));
        worker.spawn_media_requests(10, vec![1]);
        worker.finish_cached_preview(Err(anyhow::anyhow!("corrupt")));
        assert!(!worker.state.open_messages()[0].media_pending());
        assert_eq!(worker.state.open_messages()[0].sticker_emoji(), Some("🐱"));
        for reset in [Delta::CacheCleared, Delta::Selected(Some(11))] {
            worker.state.apply(Delta::MessageUpsert(row.clone()));
            worker.spawn_media_requests(10, vec![1]);
            assert_eq!(worker.cached_previews.len(), 1);
            worker.apply(reset);
            assert!(worker.cached_previews.is_empty());
        }
        assert!(mock.media_requests().is_empty());
    }

    #[tokio::test]
    async fn sticker_preview_keeps_webp_alpha_and_stops_after_a_bad_decode() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.state.apply(Delta::Selected(Some(10)));
        let path = std::env::temp_dir().join(format!("tg-sticker-{}.webp", std::process::id()));
        for (id, bytes) in [(1, WEBP), (2, &WEBP[..16])] {
            let mut row = message(id, 10, 2, false);
            row.media = Some(MediaKind::Sticker);
            row.detail = Some(Arc::new(MessageDetail::Sticker {
                emoji: "🐱".into(),
                preview: StickerPreview::Available,
            }));
            row.media_path = Some(path.clone());
            assert!(row.media_pending(), "cached files still need decoding");
            worker.state.apply(Delta::MessageUpsert(row));
            std::fs::write(&path, bytes).expect("write WebP fixture");
            let image = tg_core::tg::pixels::load(path.clone(), 720)
                .await
                .ok()
                .map(|pixels| {
                    Arc::new(RasterImage {
                        width: pixels.width,
                        height: pixels.height,
                        rgba: Arc::from(pixels.bytes),
                    })
                });
            worker
                .live_event(LiveEvent::MediaReady {
                    chat_id: 10,
                    message_id: id,
                    path: path.clone(),
                    image,
                })
                .await;
        }
        let _ = std::fs::remove_file(path);
        let rows = &worker.state.messages[&10];
        let image = rows[0].media_image.as_ref().expect("decoded WebP");
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!((image.rgba[3], image.rgba[7]), (0, 255));
        assert!(rows[1].media_image.is_none());
        assert_eq!(rows[1].sticker_emoji(), Some("🐱"));
        assert!(
            !rows[1].media_pending(),
            "a corrupt sticker must stop retrying"
        );
        // A queued scroll may still refer to the old list of pending IDs.
        let mut pending = message(3, 10, 2, false);
        pending.media = Some(MediaKind::Sticker);
        worker.apply(Delta::MessageUpsert(pending));
        worker
            .handle(UserAction::RequestMedia {
                chat: 10,
                message_ids: vec![1, 2, 3],
            })
            .await;
        wait_for_media_requests(&mock, &[(10, vec![3])]).await;
        worker.state.apply(Delta::CacheCleared);
        assert!(worker.state.messages[&10]
            .iter()
            .all(Message::media_pending));
    }

    #[tokio::test]
    async fn clearing_the_cache_emits_a_delta_and_forgets_media_paths() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let mut row = message(1, 10, 2, false);
        row.media = Some(crate::model::MediaKind::Photo);
        row.media_path = Some(std::path::PathBuf::from("media/1.jpg"));
        row.media_image = Some(Arc::new(crate::model::RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from(vec![1, 2, 3, 255]),
        }));
        worker.state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![row],
            prepend: false,
        });

        worker.handle(UserAction::ClearCache).await;
        let outcome = worker.storage.jobs.join_next().await.expect("clear");
        worker.finish_storage(outcome, tokio::time::Instant::now());
        assert!(worker.state.messages[&10][0].media_path.is_none());
        assert!(worker.state.messages[&10][0].media_image.is_none());
        let mut saw_cleared = false;
        while let Ok(delta) = delta_rx.try_recv() {
            saw_cleared |= delta == Delta::CacheCleared;
        }
        assert!(saw_cleared);
    }

    #[tokio::test]
    async fn clipboard_photo_preserves_pixels_in_either_echo_order() {
        for echo_first in [true, false] {
            let mock = MockTg::new();
            let (_tx, rx) = mpsc::unbounded_channel();
            let (out, _) = mpsc::unbounded_channel();
            let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
            worker.apply(Delta::Selected(Some(13)));
            let photo = crate::paste::Photo::from_rgba(2, 2, vec![123; 16]).expect("photo");
            worker
                .handle(UserAction::SendPhoto {
                    chat: 13,
                    photo,
                    caption: "Подпись 📷".into(),
                })
                .await;
            assert_eq!(worker.state.open_messages()[0].text, "Подпись 📷");
            let outcome = worker.uploads.recv().await.expect("upload");
            let echo = worker.live.try_recv().expect("echo");
            if echo_first {
                worker.live_event(echo).await;
                worker.finish_upload(outcome);
            } else {
                worker.finish_upload(outcome);
                worker.live_event(echo).await;
            }
            assert_eq!(worker.state.open_messages().len(), 1);
            assert_eq!(worker.state.open_messages()[0].text, "Подпись 📷");
            assert!(
                worker.state.open_messages()[0].media_image.is_some(),
                "echo_first={echo_first}"
            );
        }
    }

    #[tokio::test]
    async fn clipboard_photo_drops_pending_file_on_failure_and_retries_once() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(13)));
        let photo = crate::paste::Photo::from_rgba(2, 2, vec![123; 16]).expect("photo");
        let pending =
            Worker::<MockTg>::attachment_row(13, MediaKind::Photo, "retry caption".into());
        let random_id = pending.random_id;
        let id = pending.id;
        worker.apply(Delta::MessageUpsert(pending.clone()));
        let file = photo.write().expect("fixture");
        let path = file.path.clone();
        worker
            .retry_media
            .insert(random_id, RetryMedia::Photo(photo, None));
        worker.finish_upload(UploadOutcome {
            chat: 13,
            random_id,
            result: Ok(pending),
            temporary: Some(file),
        });
        assert!(path.is_file());
        worker
            .live_event(LiveEvent::SendFailed {
                random_id,
                code: 400,
                error: "failed".into(),
            })
            .await;
        assert!(!path.exists());
        assert_eq!(worker.state.open_messages()[0].state, SendState::Failed);
        for _ in 0..2 {
            worker.handle(UserAction::Retry { chat: 13, id }).await;
        }
        let outcome = worker.uploads.recv().await.expect("retry");
        assert!(outcome.temporary.is_some());
        assert_eq!(
            outcome.result.as_ref().expect("photo").text,
            "retry caption"
        );
        worker.finish_upload(outcome);
        assert!(worker.retry_media.is_empty());
        assert_eq!(worker.state.open_messages().len(), 1);
        assert_eq!(worker.state.open_messages()[0].state, SendState::Sent);
        assert_eq!(
            mock.history(13, i64::MAX, 10).await.expect("history").len(),
            1
        );
    }

    #[tokio::test]
    async fn clipboard_photo_uses_one_upload_with_preview_and_cleans_up_on_ack() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(13)));
        let photo = crate::paste::Photo::from_rgba(2, 2, vec![123; 16]).expect("photo");
        worker
            .handle(UserAction::SendPhoto {
                chat: 13,
                photo,
                caption: String::new(),
            })
            .await;
        let row = &worker.state.open_messages()[0];
        assert!(row.media_image.is_some());
        assert!(row.text.is_empty());
        let outcome = worker.uploads.recv().await.expect("upload");
        let path = outcome.temporary.as_ref().expect("temporary").path.clone();
        assert!(path.is_file());
        worker.apply(Delta::Selected(Some(10)));
        worker.finish_upload(outcome);
        assert!(!path.exists());
        assert_eq!(
            mock.history(13, i64::MAX, 10).await.expect("history").len(),
            1
        );
        let row = &worker.state.messages[&13][0];
        assert_eq!(row.media, Some(MediaKind::Photo));
        assert_eq!(row.state, SendState::Sent);
        assert!(row.media_image.is_some());
    }

    #[tokio::test]
    async fn attaching_a_file_replaces_the_placeholder_after_upload() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.state.apply(Delta::Selected(Some(10)));

        worker
            .handle(UserAction::Attach {
                chat: 10,
                path: std::path::PathBuf::from("photo.jpg"),
            })
            .await;

        let placeholder = worker
            .state
            .messages
            .get(&10)
            .and_then(|feed| feed.first())
            .expect("pending attachment");
        assert!(placeholder.id < 0);
        assert_eq!(placeholder.state, SendState::Sending);
        let random_id = placeholder.random_id;

        let outcome =
            tokio::time::timeout(std::time::Duration::from_secs(2), worker.uploads.recv())
                .await
                .expect("mock upload completes")
                .expect("upload outcome is sent");
        worker.finish_upload(outcome);

        let feed = worker.state.messages.get(&10).expect("sent attachment");
        assert_eq!(feed.len(), 1);
        assert!(feed[0].id > 0);
        assert_eq!(feed[0].random_id, random_id);
        assert_eq!(feed[0].state, SendState::Sent);
        assert_eq!(feed[0].media, Some(crate::model::MediaKind::Photo));
        assert_eq!(feed[0].text, "photo.jpg");
        assert!(feed[0].outgoing);
        wait_for_media_requests(&mock, &[(10, vec![feed[0].id])]).await;
    }

    #[tokio::test]
    async fn dropping_the_worker_during_a_blocked_send_is_clean() {
        // The worker can close its outcome receivers before a send finishes.
        let mock = MockTg::new();
        let (gate, mut started) = mock.hold_sends();
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        let worker_task = tokio::spawn(async move { worker.run().await });

        action_tx
            .send(UserAction::Send {
                chat: 10,
                text: "hello".into(),
                reply_to: None,
            })
            .expect("send queued");
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
            .await
            .expect("optimistic row published");
        started.recv().await.expect("mock send started");

        worker_task.abort();
        gate.add_permits(1);
        // The delta sender drops with the worker: the receiver drains
        // queued deltas then reports closed, promptly and without panic.
        let drained = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while delta_rx.recv().await.is_some() {}
        })
        .await;
        assert!(drained.is_ok(), "delta channel closes cleanly on drop");
    }

    #[tokio::test]
    async fn worker_processes_actions_while_a_send_is_blocked() {
        let mock = MockTg::new();
        let (gate, mut started) = mock.hold_sends();
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        let worker_task = tokio::spawn(async move { worker.run().await });

        action_tx
            .send(UserAction::Send {
                chat: 10,
                text: "hello".into(),
                reply_to: None,
            })
            .expect("send queued");
        let pending = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
            .await
            .expect("optimistic row is published")
            .expect("optimistic delta");
        let Delta::MessageUpsert(ref message) = pending else {
            panic!("a send starts by publishing its row");
        };
        assert_eq!(message.state, SendState::Sending);
        started
            .recv()
            .await
            .expect("mock send started and is waiting");

        action_tx
            .send(UserAction::ToggleEmoji)
            .expect("second action queued during send");
        let during = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
            .await
            .expect("worker remains responsive during a send")
            .expect("worker emits the second action");
        assert_eq!(during, Delta::EmojiToggle);

        gate.add_permits(1);
        let mut visible = State::new();
        visible.apply(pending);
        visible.apply(during);
        loop {
            let delta = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
                .await
                .expect("send result is processed")
                .expect("worker emits the send result");
            let settled =
                matches!(&delta, Delta::MessageUpsert(message) if message.state == SendState::Sent);
            visible.apply(delta);
            if settled {
                break;
            }
        }

        drop(action_tx);
        worker_task
            .await
            .expect("worker exits after its action channel closes");
    }

    #[tokio::test]
    async fn worker_processes_actions_while_an_attachment_upload_is_blocked() {
        let mock = MockTg::new();
        let (gate, mut started) = mock.hold_uploads();
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        let worker_task = tokio::spawn(async move { worker.run().await });

        action_tx
            .send(UserAction::Attach {
                chat: 10,
                path: std::path::PathBuf::from("photo.jpg"),
            })
            .expect("attachment action queued");
        let pending = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
            .await
            .expect("placeholder is published")
            .expect("placeholder delta");
        let Delta::MessageUpsert(ref placeholder) = pending else {
            panic!("attachment starts by publishing a placeholder");
        };
        assert!(placeholder.id < 0);
        assert_eq!(placeholder.state, SendState::Sending);
        let random_id = placeholder.random_id;
        started
            .recv()
            .await
            .expect("mock upload started and is waiting on its gate");

        action_tx
            .send(UserAction::ToggleEmoji)
            .expect("second action queued during upload");
        let during_upload =
            tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
                .await
                .expect("worker remains responsive during upload")
                .expect("worker emits the second action");
        assert_eq!(during_upload, Delta::EmojiToggle);

        gate.add_permits(1);
        let mut visible = State::new();
        visible.apply(pending);
        visible.apply(during_upload);
        let mut duplicate = None;
        loop {
            let delta = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
                .await
                .expect("upload result is processed")
                .expect("worker emits upload result");
            let completed = matches!(
                &delta,
                Delta::MessageUpsert(message)
                    if message.id > 0 && message.random_id == random_id
            );
            let source = match &delta {
                Delta::MessageUpsert(row) if row.id > 0 && row.random_id == 0 => {
                    "MessageUpsert: server row without a send token"
                }
                Delta::MessageUpsert(_) => "MessageUpsert: local or correlated row",
                Delta::Messages { .. } => "Messages: history",
                _ => "other delta",
            };
            visible.apply(delta);
            if visible.messages[&10].len() > 1 {
                duplicate.get_or_insert(source);
            }
            if completed {
                break;
            }
        }
        let feed = visible.messages.get(&10).expect("visible attachment");
        assert_eq!(feed.len(), 1, "the sent message replaces its placeholder");
        assert!(feed[0].id > 0);
        assert_eq!(feed[0].state, SendState::Sent);

        drop(action_tx);
        worker_task
            .await
            .expect("worker exits after its action channel closes");
        assert!(started.try_recv().is_err(), "one upload RPC was started");
        assert_eq!(duplicate, None, "first delta showing a second photo");
    }

    #[tokio::test]
    async fn failed_attachment_marks_its_placeholder_failed() {
        let mock = MockTg::new();
        mock.fail_uploads();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);

        worker
            .handle(UserAction::Attach {
                chat: 10,
                path: std::path::PathBuf::from("photo.jpg"),
            })
            .await;
        let outcome =
            tokio::time::timeout(std::time::Duration::from_secs(2), worker.uploads.recv())
                .await
                .expect("failed upload completes")
                .expect("failure outcome is sent");
        worker.finish_upload(outcome);

        let feed = worker.state.messages.get(&10).expect("failed attachment");
        assert_eq!(feed.len(), 1);
        assert_eq!(feed[0].state, SendState::Failed);
    }

    #[tokio::test]
    async fn profile_photo_is_scoped_to_the_open_peer_and_leaves_sidebar_small() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Chats(mock.chats().await.unwrap()));
        worker.handle(UserAction::SelectChat(11)).await;
        worker.handle(UserAction::OpenProfile(11)).await;
        let photo = worker
            .profile_photo
            .join_next()
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(photo.1.width >= 112);
        worker.finish_profile_photo(photo.clone());
        assert!(worker.state.profile_photo.is_some());
        assert!(worker
            .state
            .chats
            .iter()
            .find(|c| c.id == 11)
            .unwrap()
            .avatar
            .is_none());
        worker.handle(UserAction::CloseProfile).await;
        worker.finish_profile_photo(photo.clone());
        assert!(worker.state.profile_photo.is_none());
        worker.handle(UserAction::SelectChat(10)).await;
        worker.handle(UserAction::OpenProfile(10)).await;
        worker.finish_profile_photo(photo);
        assert!(worker.state.profile_photo.is_none());
        worker.handle(UserAction::CloseProfile).await;
        assert!(worker.profile_photo.is_empty());
    }

    #[tokio::test]
    async fn sticker_without_a_thumbnail_is_skipped_on_chat_open() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.handle(UserAction::SelectChat(10)).await;
        let sticker = worker
            .state
            .open_messages()
            .iter()
            .find(|row| row.media == Some(crate::model::MediaKind::Sticker))
            .expect("sticker in the mock feed");
        assert!(sticker.text.is_empty());
        assert_eq!(sticker.sticker_emoji(), Some("🐱"));
        assert!(!sticker.media_pending());
        // Only the photo should be queued.
        wait_for_media_requests(&mock, &[(10, vec![4])]).await;
    }

    #[tokio::test]
    async fn incoming_media_in_the_open_chat_requests_its_preview() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.state.apply(Delta::Selected(Some(10)));
        let mut incoming = message(900, 10, 2, false);
        incoming.media = Some(crate::model::MediaKind::Photo);

        worker.live_event(LiveEvent::NewMessage(incoming)).await;

        wait_for_media_requests(&mock, &[(10, vec![900])]).await;
    }

    #[tokio::test]
    async fn the_worker_stays_responsive_while_a_media_request_is_in_flight() {
        // T20/A3: media and avatar fetches used to be awaited inline
        // in the serial worker loop, so one slow request froze live
        // events and actions behind it. They now run on background
        // tasks (results stay chat-scoped, so a late completion can
        // only land in its own chat's feed).
        let mock = MockTg::new();
        let (gate, mut started) = mock.hold_media();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.state.apply(Delta::Chats(vec![stale_chat_10()]));
        worker.state.apply(Delta::Selected(Some(10)));

        let mut photo = message(900, 10, 2, false);
        photo.media = Some(MediaKind::Photo);
        worker.apply(Delta::MessageUpsert(photo));
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            worker.handle(UserAction::RequestMedia {
                chat: 10,
                message_ids: vec![900],
            }),
        )
        .await
        .expect("a media request must not block the worker loop");
        tokio::time::timeout(std::time::Duration::from_secs(2), started.recv())
            .await
            .expect("background media request starts")
            .expect("start signal arrives");
        assert_eq!(mock.media_requests(), vec![(10, vec![900])]);

        // Live events flow while the request is parked on the gate.
        worker
            .live_event(LiveEvent::ChatReadInbox {
                chat_id: 10,
                unread_count: 7,
            })
            .await;
        assert_eq!(unread_of(&worker, 10), Some(7));

        gate.add_permits(1);
    }

    #[tokio::test]
    async fn jumping_to_a_message_loads_the_page_ending_at_it() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);

        worker.handle(UserAction::JumpTo { chat: 10, id: 5 }).await;

        assert_eq!(worker.state.selected, Some(10));
        let feed = worker.state.messages.get(&10).expect("jumped page");
        assert_eq!(feed.last().map(|message| message.id), Some(5));
        assert!(feed.iter().all(|message| message.id <= 5));
    }

    #[tokio::test]
    async fn jumping_to_an_already_loaded_message_requests_a_scroll() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);

        worker.handle(UserAction::SelectChat(10)).await;
        while delta_rx.try_recv().is_ok() {}

        worker.handle(UserAction::JumpTo { chat: 10, id: 5 }).await;

        let mut scrolled = false;
        while let Ok(delta) = delta_rx.try_recv() {
            if delta
                == (Delta::ScrollTo {
                    chat_id: 10,
                    message_id: 5,
                })
            {
                scrolled = true;
            }
        }
        assert!(scrolled, "a loaded reply target must still be revealed");
        assert_eq!(
            worker.state.messages.get(&10).map(Vec::len),
            Some(8),
            "a loaded jump must not reload the conversation"
        );
    }

    #[tokio::test]
    async fn a_failed_reaction_rolls_back_the_optimistic_chip() {
        let mock = MockTg::new();
        mock.fail_reacts();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        while deltas.try_recv().is_ok() {}
        let id = worker.state.open_messages()[0].id;

        worker
            .handle(UserAction::React {
                chat: 10,
                id,
                emoji: "👍".into(),
            })
            .await;

        let mut updates = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            if let Delta::Reactions { reactions, .. } = delta {
                updates.push(reactions);
            }
        }
        assert_eq!(updates.len(), 2, "optimistic then rollback");
        assert_eq!(updates[0].len(), 1);
        assert_eq!(updates[1].len(), 0);
        assert_eq!(
            worker
                .state
                .open_messages()
                .iter()
                .find(|message| message.id == id)
                .expect("reacted row")
                .reactions
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn requesting_available_reactions_stores_the_picker_options() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        let id = worker.state.open_messages()[0].id;

        worker
            .handle(UserAction::RequestAvailableReactions { chat: 10, id })
            .await;

        let (chat, message, emojis) = worker
            .state
            .reaction_options
            .clone()
            .expect("picker options stored");
        assert_eq!((chat, message), (10, id));
        assert!(emojis.contains(&"👍".to_owned()));
        assert!(emojis.len() > 1, "picker offers more than the quick action");
    }

    #[tokio::test]
    async fn menu_requests_return_rights_and_reactions_for_the_captured_message() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (out, mut rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, out);
        worker
            .handle(UserAction::RequestMenu {
                chat: 10,
                id: 2,
                request: 23,
            })
            .await;
        let mut rights = false;
        let mut reactions = false;
        for _ in 0..2 {
            match tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
                .await
                .unwrap()
                .unwrap()
            {
                Delta::MenuRights {
                    request: 23,
                    rights: Some(value),
                } => rights = value.copy && value.edit && value.revoke,
                Delta::MenuReactions {
                    request: 23,
                    emojis,
                } => reactions = emojis.len() > 5,
                other => panic!("unexpected result {other:?}"),
            }
        }
        assert!(rights && reactions);
    }

    #[tokio::test]
    async fn poll_and_checklist_changes_wait_for_the_targeted_server_row() {
        use crate::model::MessageDetail;
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(11)).await;
        let row = |id| {
            worker
                .state
                .open_messages()
                .iter()
                .find(|m| m.id == id)
                .unwrap()
                .clone()
        };
        let poll = row(6);
        let list = row(7);
        worker
            .handle(UserAction::Vote {
                chat: 11,
                id: poll.id,
                options: vec![1],
            })
            .await;
        worker
            .handle(UserAction::SetTask {
                chat: 11,
                id: list.id,
                task: 42,
                done: true,
            })
            .await;
        assert_eq!(worker.state.open_messages()[5], poll);
        assert_eq!(worker.state.open_messages()[6], list);
        while let Ok(event) = worker.live.try_recv() {
            worker.live_event(event).await;
        }
        let rows = worker.state.open_messages();
        assert!(
            matches!(rows[5].detail.as_deref(), Some(MessageDetail::Poll(p)) if p.options[1].chosen && !p.options[0].chosen && p.options[1].voters == Some(1) && p.options[0].voters == Some(0))
        );
        assert!(
            matches!(rows[6].detail.as_deref(), Some(MessageDetail::Checklist { tasks, .. }) if tasks[1].done && tasks[1].id == 42)
        );
    }

    #[tokio::test]
    async fn reacting_updates_the_message_counters() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        let id = worker.state.open_messages()[0].id;

        worker
            .handle(UserAction::React {
                chat: 10,
                id,
                emoji: "👍".into(),
            })
            .await;
        loop {
            let event = worker.live.recv().await.expect("live event");
            let reacted = matches!(event, LiveEvent::Reactions { .. });
            worker.live_event(event).await;
            if reacted {
                break;
            }
        }

        let reactions = &worker
            .state
            .open_messages()
            .iter()
            .find(|message| message.id == id)
            .expect("reacted message")
            .reactions;
        assert_eq!(reactions.len(), 1);
        assert_eq!(reactions[0].emoji, "👍");
        assert_eq!(reactions[0].count, 1);
        assert!(reactions[0].chosen);
    }

    #[tokio::test]
    async fn a_failed_read_restores_the_unread_badge() {
        let mock = MockTg::new();
        mock.fail_reads();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker
            .state
            .apply(Delta::Chats(mock.chats().await.expect("fixtures")));
        let before = worker
            .state
            .chats
            .iter()
            .find(|chat| chat.id == 11)
            .map(|chat| chat.unread)
            .expect("fixture chat");
        assert!(before > 0);

        worker.handle(UserAction::SelectChat(11)).await;
        // No optimistic clear: the badge is untouched until confirmation.
        assert_eq!(unread_of(&worker, 11), Some(before));
        let outcome = worker.reads_done.recv().await.expect("read outcome");
        assert!(!outcome.ok);
        worker.finish_read(outcome);

        assert_eq!(
            worker
                .state
                .chats
                .iter()
                .find(|chat| chat.id == 11)
                .map(|chat| chat.unread),
            Some(before)
        );
    }

    #[tokio::test]
    async fn a_successful_read_clears_the_badge_only_after_confirmation() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker
            .state
            .apply(Delta::Chats(mock.chats().await.expect("fixtures")));
        let before = unread_of(&worker, 11).expect("fixture chat");
        assert!(before > 0);

        worker.handle(UserAction::SelectChat(11)).await;

        assert_eq!(unread_of(&worker, 11), Some(before));
        assert!(!drain(&mut deltas).contains(&Delta::ChatRead(11)));

        let outcome = worker.reads_done.recv().await.expect("read outcome");
        assert!(outcome.ok);
        assert_eq!(outcome.chat, 11);
        worker.finish_read(outcome);

        assert_eq!(unread_of(&worker, 11), Some(0));
        assert!(drain(&mut deltas).contains(&Delta::ChatRead(11)));
    }

    #[tokio::test]
    async fn load_newer_restores_a_trimmed_tail() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker
            .state
            .apply(Delta::Chats(mock.chats().await.expect("fixtures")));
        worker.handle(UserAction::SelectChat(10)).await;
        // Simulate a window whose newest rows were trimmed while paging up.
        let tail = worker
            .state
            .messages
            .get_mut(&10)
            .expect("loaded feed")
            .last()
            .expect("newest row")
            .id;
        worker
            .state
            .messages
            .get_mut(&10)
            .expect("loaded feed")
            .truncate(6);

        worker.handle(UserAction::LoadNewer(10)).await;

        let feed = &worker.state.messages[&10];
        assert_eq!(feed.last().map(|row| row.id), Some(tail));
        assert_eq!(feed.len(), 8);

        // Already at the tail: a second request changes nothing.
        worker.handle(UserAction::LoadNewer(10)).await;
        assert_eq!(worker.state.messages[&10].len(), 8);
    }

    #[tokio::test]
    async fn a_failed_read_never_emits_chat_read_and_retries_once() {
        let mock = MockTg::new();
        mock.fail_reads();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker
            .state
            .apply(Delta::Chats(mock.chats().await.expect("fixtures")));
        let before = unread_of(&worker, 11).expect("fixture chat");
        assert!(before > 0);

        worker.handle(UserAction::SelectChat(11)).await;
        assert_eq!(unread_of(&worker, 11), Some(before));
        assert!(!drain(&mut deltas).contains(&Delta::ChatRead(11)));

        let first = worker.reads_done.recv().await.expect("read outcome");
        assert!(!first.ok);
        let target = first.id;
        worker.finish_read(first);

        // The single retry is in flight; the badge is still not cleared.
        assert_eq!(unread_of(&worker, 11), Some(before));
        assert!(!drain(&mut deltas).contains(&Delta::ChatRead(11)));

        let retry = worker.reads_done.recv().await.expect("retry outcome");
        assert!(!retry.ok);
        assert_eq!((retry.chat, retry.id), (11, target));
        worker.finish_read(retry);

        assert_eq!(unread_of(&worker, 11), Some(before));
        assert!(!drain(&mut deltas).contains(&Delta::ChatRead(11)));
        assert!(matches!(
            worker.reads_done.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
    }

    #[tokio::test]
    async fn a_transient_read_failure_retries_once_and_then_clears() {
        let mock = MockTg::new();
        mock.fail_next_read();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker
            .state
            .apply(Delta::Chats(mock.chats().await.expect("fixtures")));
        let before = unread_of(&worker, 11).expect("fixture chat");
        assert!(before > 0);

        worker.handle(UserAction::SelectChat(11)).await;
        let _ = drain(&mut deltas);

        let first = worker.reads_done.recv().await.expect("read outcome");
        assert!(!first.ok);
        let target = first.id;
        worker.finish_read(first);
        assert_eq!(unread_of(&worker, 11), Some(before));
        assert!(!drain(&mut deltas).contains(&Delta::ChatRead(11)));

        let retry = worker.reads_done.recv().await.expect("retry outcome");
        assert!(retry.ok);
        assert_eq!((retry.chat, retry.id), (11, target));
        worker.finish_read(retry);

        assert_eq!(unread_of(&worker, 11), Some(0));
        assert!(drain(&mut deltas).contains(&Delta::ChatRead(11)));
    }

    #[tokio::test]
    async fn marking_a_chat_read_clears_its_badge() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker
            .state
            .apply(Delta::Chats(mock.chats().await.expect("fixtures")));
        assert!(worker
            .state
            .chats
            .iter()
            .find(|chat| chat.id == 11)
            .is_some_and(|chat| chat.unread > 0));
        // MarkRead needs a loaded target to confirm against the server.
        let history = mock.history(11, i64::MAX, 100).await.expect("fixtures");
        worker.state.apply(Delta::Messages {
            chat_id: 11,
            messages: history,
            prepend: false,
        });

        worker.handle(UserAction::MarkRead { chat: 11 }).await;
        assert!(unread_of(&worker, 11).is_some_and(|unread| unread > 0));

        let outcome = worker.reads_done.recv().await.expect("read outcome");
        assert!(outcome.ok);
        worker.finish_read(outcome);

        assert_eq!(unread_of(&worker, 11), Some(0));
    }

    #[tokio::test]
    async fn outgoing_order_permutations_keep_one_row_after_each_delta() {
        for order in ["ead", "eda", "aed", "ade", "dea", "dae"] {
            let mock = MockTg::new();
            let (_actions, rx) = mpsc::unbounded_channel();
            let (out, mut deltas) = mpsc::unbounded_channel();
            let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
            worker.send_to(13, "same".into(), None);
            let mut direct = Some(worker.sends.recv().await.expect("send completed"));
            let mut ack = Some(worker.live.try_recv().expect("ack"));
            let LiveEvent::NewMessage(mut server) = worker.live.try_recv().expect("echo") else {
                panic!("expected server row")
            };
            let token = server.random_id;
            server.random_id = 0;
            server.views = 5;
            let mut ui = State::new();
            for event in order.chars() {
                match event {
                    'e' => {
                        worker
                            .live_event(LiveEvent::FeedMessage(server.clone()))
                            .await
                    }
                    'a' => worker.live_event(ack.take().expect("one ack")).await,
                    'd' => worker.finish_send(direct.take().expect("one direct response")),
                    _ => unreachable!(),
                }
                while let Ok(delta) = deltas.try_recv() {
                    ui.apply(delta);
                    assert_eq!(ui.messages[&13].len(), 1, "{order}: after {event}");
                }
            }
            let row = &ui.messages[&13][0];
            assert_eq!(
                (row.id, row.random_id, row.views, row.state),
                (server.id, token, 5, SendState::Sent),
                "{order}"
            );
        }
    }

    #[tokio::test]
    async fn outgoing_history_before_ack_keeps_another_devices_copy_and_server_details() {
        let mock = MockTg::new();
        let (_actions, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.select_chat(13).await;
        worker.send_to(13, "same".into(), None);
        let outcome = worker.sends.recv().await.expect("sent");
        let token = outcome.message.random_id;
        let mut server = mock
            .history(13, i64::MAX, 1)
            .await
            .expect("history")
            .remove(0);
        let id = server.id;
        server.random_id = 0;
        server.views = 7;
        let mut other = server.clone();
        other.id += 1;
        mock.replace_history(13, vec![server, other]);
        worker.live_event(LiveEvent::Resync).await;
        worker.finish_send(outcome);
        let mut ui = State::new();
        while let Ok(delta) = deltas.try_recv() {
            ui.apply(delta);
            assert!(
                ui.open_messages().len() <= 2,
                "placeholder and both copies were visible"
            );
        }
        let rows = ui.open_messages();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].id, rows[0].random_id, rows[0].views),
            (id, token, 7)
        );
        assert_eq!((rows[1].id, rows[1].random_id), (id + 1, 0));
    }

    #[tokio::test]
    async fn outgoing_sticker_keeps_the_server_preview_when_ack_arrives_last() {
        let mock = MockTg::new();
        let (_actions, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.state.apply(Delta::Selected(Some(13)));
        let mut sticker = mock.stickers().await.expect("stickers").remove(0);
        sticker.has_preview = true;
        worker.send_sticker_to(13, sticker);
        let outcome = worker.sends.recv().await.expect("sticker response");
        let ack = worker.live.try_recv().expect("sticker ack");
        let LiveEvent::NewMessage(mut server) = worker.live.try_recv().expect("server row") else {
            panic!("expected a sticker row");
        };
        assert_eq!(
            mock.history(13, i64::MAX, 10).await.expect("history").len(),
            1
        );

        // TDLib feed copies have no worker token. Deliver one before its ACK.
        server.random_id = 0;
        let id = server.id;
        worker.live_event(LiveEvent::FeedMessage(server)).await;
        let image = Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from([1, 2, 3, 128]),
        });
        worker
            .live_event(LiveEvent::MediaReady {
                chat_id: 13,
                message_id: id,
                path: "preview.webp".into(),
                image: Some(Arc::clone(&image)),
            })
            .await;
        worker.live_event(ack).await;
        worker.finish_send(outcome);

        let mut ui = State::new();
        let mut peak = 0;
        while let Ok(delta) = deltas.try_recv() {
            ui.apply(delta);
            peak = peak.max(ui.messages[&13].len());
        }
        let rows = &ui.messages[&13];
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].id, rows[0].state), (id, SendState::Sent));
        assert_eq!(
            rows[0].media_image.as_ref(),
            Some(&image),
            "ACK dropped the raster"
        );
        assert_eq!(peak, 1, "the sticker was visible twice before ACK");
        tokio::task::yield_now().await;
        assert_eq!(
            mock.media_requests(),
            [(13, vec![id])],
            "ACK requested a second decode"
        );
    }

    #[tokio::test]
    async fn outgoing_retry_and_identical_send_stay_distinct_across_a_chat_switch() {
        let mock = MockTg::new();
        let (gate, started) = mock.hold_sends();
        let (_actions, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.select_chat(13).await;
        mock.set_flood(true);
        gate.add_permits(1);
        worker.send_to(13, "same".into(), None);
        let failure = worker.sends.recv().await.expect("failed response");
        worker.finish_send(failure);
        let failed = &worker.state.open_messages()[0];
        assert_eq!(failed.state, SendState::Failed);
        let id = failed.id;
        let token = failed.random_id;

        mock.set_flood(false);
        worker.handle(UserAction::Retry { chat: 13, id }).await;
        worker.send_to(13, "same".into(), None);
        worker.select_chat(14).await;
        gate.add_permits(2);
        let first = worker.sends.recv().await.expect("first response");
        let second = worker.sends.recv().await.expect("second response");
        while let Ok(event) = worker.live.try_recv() {
            worker.live_event(event).await;
        }
        worker.finish_send(second);
        worker.finish_send(first);
        assert_eq!(started.len(), 3, "failure, one retry and one new send");
        let server = mock.history(13, i64::MAX, 10).await.expect("history");
        assert_eq!(server.len(), 2);
        assert_ne!(server[0].id, server[1].id);

        let mut ui = State::new();
        let mut tokens = HashSet::new();
        while let Ok(delta) = deltas.try_recv() {
            if let Delta::MessageUpsert(row) = &delta {
                if row.state == SendState::Sending {
                    tokens.insert(row.random_id);
                }
            }
            ui.apply(delta);
            assert_eq!(ui.messages.get(&13).map_or(0, Vec::len), tokens.len());
        }
        assert_eq!(tokens.len(), 2);
        assert!(tokens.contains(&token));
        assert_eq!(ui.selected, Some(14));
        assert!(ui.open_messages().is_empty());
        for sent in server {
            assert!(ui.messages[&13].iter().any(|row| row.id == sent.id
                && row.random_id == sent.random_id
                && row.state == SendState::Sent));
        }
    }

    #[tokio::test]
    async fn incoming_messages_during_dialog_load_reach_the_ui_once_per_chat() {
        let mock = MockTg::new();
        let (actions, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        // The pinned team chat opens first, ahead of the private chat.
        let first = message(9001, 11, 2, false);
        let other = message(9001, 10, 3, false);
        mock.emit_during_dialogs(vec![
            LiveEvent::FeedMessage(first.clone()),
            LiveEvent::FeedMessage(first),
            LiveEvent::FeedMessage(other),
            LiveEvent::FeedMessage(message(9002, 11, 2, false)),
        ]);
        actions.send(UserAction::Bootstrap).expect("bootstrap");
        let mut ui = State::new();
        let replay = async {
            while let Some(delta) = deltas.recv().await {
                let last = matches!(&delta, Delta::MessageUpsert(row) if row.id == 9002);
                ui.apply(delta);
                for chat in [10, 11] {
                    let count = ui
                        .messages
                        .get(&chat)
                        .into_iter()
                        .flatten()
                        .filter(|row| row.id == 9001)
                        .count();
                    assert!(count <= 1);
                }
                if last {
                    return;
                }
            }
            panic!("missing final message");
        };
        tokio::select! {
            () = worker.run() => panic!("worker stopped"),
            () = replay => {},
            () = tokio::time::sleep(std::time::Duration::from_secs(2)) => panic!("delivery timed out"),
        }
        assert_eq!(ui.login, LoginStep::LoggedIn);
        assert_eq!(ui.selected, Some(11));
        for (chat, expected) in [(11, vec![9001, 9002]), (10, vec![9001])] {
            let ids: Vec<_> = ui.messages[&chat]
                .iter()
                .filter(|row| row.id >= 9001)
                .map(|row| row.id)
                .collect();
            assert_eq!(ids, expected);
        }
    }

    #[tokio::test]
    async fn picker_retries_a_failed_window_without_repeating_completed_tiles() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Stickers(mock.stickers().await.expect("catalogue")));
        worker.apply(Delta::EmojiToggle);
        worker.handle(UserAction::StickerWindow(0)).await;
        let (id, _) = worker
            .thumbnails
            .join_next()
            .await
            .expect("task")
            .expect("result");
        worker.finish_thumbnail((id.clone(), None));
        while let Some(done) = worker.thumbnails.join_next().await {
            worker.finish_thumbnail(done.expect("decode"));
        }
        assert!(!worker.state.sticker_images.contains_key(&id));
        worker.handle(UserAction::StickerWindow(0)).await;
        assert_eq!(worker.thumbnails.len(), 1);
        let retry = worker
            .thumbnails
            .join_next()
            .await
            .expect("retry")
            .expect("result");
        assert_eq!(retry.0, id);
        worker.finish_thumbnail(retry);
        assert_eq!(
            worker.state.sticker_images.len(),
            worker.state.stickers.len()
        );
    }

    #[tokio::test]
    async fn picker_can_load_a_remote_window_once_or_when_auto_download_resumes() {
        for manual in [true, false] {
            let mock = MockTg::new();
            let (_tx, rx) = mpsc::unbounded_channel();
            let (out, _) = mpsc::unbounded_channel();
            let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
            let stickers = mock.stickers().await.expect("catalogue");
            let last = stickers.last().expect("fixture").remote_id.clone();
            worker.apply(Delta::Stickers(stickers));
            worker.apply(Delta::EmojiToggle);
            worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
            worker
                .handle(UserAction::StickerWindow(worker.state.stickers.len() - 1))
                .await;
            while let Some(done) = worker.thumbnails.join_next().await {
                worker.finish_thumbnail(done.expect("cache lookup"));
            }
            assert!(worker.state.sticker_images.is_empty());
            worker
                .handle(if manual {
                    UserAction::LoadStickerPreviews
                } else {
                    UserAction::SetAutoDownloadMedia(true)
                })
                .await;
            while let Some(done) = worker.thumbnails.join_next().await {
                worker.finish_thumbnail(done.expect("decode"));
            }
            assert_eq!(worker.state.sticker_images.len(), 1);
            assert!(worker.state.sticker_images.contains_key(&last));
            assert_eq!(worker.state.settings.auto_download_media, !manual);
            worker.handle(UserAction::StickerWindow(0)).await;
            while let Some(done) = worker.thumbnails.join_next().await {
                worker.finish_thumbnail(done.expect("new window"));
            }
            assert_eq!(
                worker.state.sticker_images.len(),
                if manual {
                    1
                } else {
                    worker.state.stickers.len()
                }
            );
            worker.handle(UserAction::CloseEmoji).await;
            worker.handle(UserAction::LoadStickerPreviews).await;
            assert!(worker.thumbnails.is_empty());
        }
    }

    #[tokio::test]
    async fn rapid_picker_scroll_keeps_only_the_last_window_queued() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        let tile = mock.stickers().await.expect("catalogue").remove(0);
        let tiles = (0..60)
            .map(|i| crate::model::StickerRef {
                remote_id: format!("tile-{i}"),
                ..tile.clone()
            })
            .collect();
        worker.apply(Delta::Stickers(tiles));
        worker.apply(Delta::EmojiToggle);
        for start in [0, 0, 10, 30, 30] {
            worker.handle(UserAction::StickerWindow(start)).await;
            assert_eq!(worker.thumbnails.len(), 4);
            assert!(worker.thumbnail_queue.len() <= 30);
        }
        while let Some(done) = worker.thumbnails.join_next().await {
            worker.finish_thumbnail(done.expect("decode"));
        }
        assert!(worker.state.sticker_images.contains_key("tile-59"));
        assert!(!worker.state.sticker_images.contains_key("tile-10"));
        assert_eq!(worker.state.sticker_images.len(), 34);
        worker.handle(UserAction::StickerWindow(0)).await;
        worker.handle(UserAction::LeaveStickers).await;
        assert!(worker.thumbnails.is_empty());
        assert!(worker.thumbnail_queue.is_empty());
        assert!(worker.state.emoji_open);
    }

    #[tokio::test]
    async fn picker_thumbnails_follow_originals_with_identical_emoji() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        let mut stickers = mock.stickers().await.expect("fixtures");
        stickers[1].emoji = stickers[0].emoji.clone();
        let first = stickers[0].remote_id.clone();
        let second = stickers[1].remote_id.clone();
        worker.apply(Delta::Selected(Some(13)));
        worker.apply(Delta::Stickers(stickers));
        worker.apply(Delta::EmojiToggle);
        worker.handle(UserAction::StickerWindow(0)).await;
        worker.handle(UserAction::StickerWindow(0)).await;
        while let Some(result) = worker.thumbnails.join_next().await {
            worker.finish_thumbnail(result.expect("decode"));
        }
        assert_ne!(
            worker.state.sticker_images[&first],
            worker.state.sticker_images[&second]
        );
        let sticker = worker.state.stickers[1].clone();
        assert_eq!(sticker.remote_id, second);
        worker
            .handle(UserAction::SendSticker { chat: 13, sticker })
            .await;
        assert!(
            matches!(worker.retry_media.values().next(), Some(RetryMedia::Sticker(row)) if row.remote_id == second)
        );
        worker.apply(Delta::CacheCleared);
        assert!(worker.state.sticker_images.is_empty());
    }

    #[tokio::test]
    async fn picker_ignores_a_second_click_and_preserves_the_draft() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.apply(Delta::Selected(Some(13)));
        worker.apply(Delta::Draft("keep".into()));
        worker.apply(Delta::EmojiToggle);
        let sticker = mock.stickers().await.expect("catalogue").remove(1);
        let click = UserAction::SendSticker { chat: 13, sticker };
        worker.handle(click.clone()).await;
        worker.handle(click).await;
        assert_eq!(worker.state.open_messages().len(), 1);
        assert!(!worker.state.emoji_open);
        assert_eq!(worker.state.draft, "keep");
        let outcome = worker.sends.recv().await.expect("send");
        worker.finish_send(outcome);
        assert_eq!(
            mock.history(13, i64::MAX, 10).await.expect("history").len(),
            1
        );
    }

    #[tokio::test]
    async fn sending_a_sticker_shows_an_optimistic_row_then_acks() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.state.apply(Delta::Selected(Some(10)));
        worker.state.apply(Delta::EmojiToggle);
        assert!(worker.state.emoji_open);

        worker
            .handle(UserAction::SendSticker {
                chat: 10,
                sticker: crate::model::StickerRef {
                    emoji: "🐱".into(),
                    has_preview: true,
                    remote_id: "remote-cat".into(),
                    width: 512,
                    height: 512,
                },
            })
            .await;

        let row = &worker.state.messages[&10][0];
        assert_eq!(row.media, Some(crate::model::MediaKind::Sticker));
        assert!(row.text.is_empty());
        assert_eq!(row.sticker_emoji(), Some("🐱"));
        assert_eq!(row.state, SendState::Sending);
        assert!(!worker.state.emoji_open, "the picker closes after sending");

        let outcome = worker.sends.recv().await.expect("send outcome");
        worker.finish_send(outcome);
        let row = &worker.state.messages[&10][0];
        assert!(row.id > 0);
        assert_eq!(row.state, SendState::Sent);
        wait_for_media_requests(&mock, &[(10, vec![row.id])]).await;
    }

    #[tokio::test]
    async fn live_sticker_ack_respects_auto_download_and_preview_availability() {
        for (enabled, has_preview) in [(true, true), (true, false), (false, true)] {
            let mock = MockTg::new();
            let (_tx, rx) = mpsc::unbounded_channel();
            let (out, _deltas) = mpsc::unbounded_channel();
            let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
            worker.state.apply(Delta::Selected(Some(10)));
            worker
                .handle(UserAction::SetAutoDownloadMedia(enabled))
                .await;
            worker.send_sticker_to(
                10,
                crate::model::StickerRef {
                    emoji: "🐱".into(),
                    remote_id: "cat".into(),
                    width: 512,
                    height: 512,
                    has_preview,
                },
            );
            let ack = worker.live.recv().await.expect("mock sticker ack");
            worker.live_event(ack).await;
            let outcome = worker.sends.recv().await.expect("send result");
            worker.finish_send(outcome);
            let row = &worker.state.open_messages()[0];
            assert_eq!(row.media_pending(), has_preview);
            assert_eq!(row.sticker_emoji(), Some("🐱"));
            tokio::task::yield_now().await;
            if enabled && has_preview {
                wait_for_media_requests(&mock, &[(10, vec![row.id])]).await;
            } else {
                assert!(mock.media_requests().is_empty());
            }
        }
    }

    #[tokio::test]
    async fn disabling_auto_download_media_blocks_client_media_requests() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);

        worker.apply(Delta::Selected(Some(10)));
        for id in 1..=3 {
            let mut sticker = message(id, 10, 2, false);
            sticker.media = Some(MediaKind::Sticker);
            worker.apply(Delta::MessageUpsert(sticker));
        }
        worker.spawn_media_requests(10, vec![1]);
        wait_for_media_requests(&mock, &[(10, vec![1])]).await;

        worker.handle(UserAction::SetAutoDownloadMedia(false)).await;
        assert!(!worker.state.settings.auto_download_media);
        worker.spawn_media_requests(10, vec![2]);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(mock.media_requests(), vec![(10, vec![1])]);

        worker.handle(UserAction::SetAutoDownloadMedia(true)).await;
        wait_for_media_requests(&mock, &[(10, vec![1]), (10, vec![3, 2, 1])]).await;
    }

    fn stale_chat_10() -> crate::model::Chat {
        crate::model::Chat {
            id: 10,
            title: "Ada".into(),
            kind: crate::model::ChatKind::Private,
            private_user_id: None,
            is_contact: false,
            is_bot: false,
            initials: "A".into(),
            color: 0x52_88_c1,
            avatar: None,
            preview: Preview::Text("friday stale".into()),
            preview_outgoing: false,
            preview_read: false,
            verified: false,
            date: 1,
            unread: 0,
            pinned: false,
            order: 0,
            muted: false,
            archived: false,
            unread_mark: false,
            online: false,
            draft: String::new(),
            folders: vec![0],
            server_folders: Vec::new(),
            has_photo: true,
        }
    }

    #[tokio::test]
    async fn a_lagged_live_stream_refetches_dialog_rows_not_only_the_open_chat() {
        // Lag recovery must refresh stale previews even with no chat selected.
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        worker.state.apply(Delta::Chats(vec![stale_chat_10()]));

        worker.recover_after_lag().await;

        let row = worker
            .state
            .chats
            .iter()
            .find(|chat| chat.id == 10)
            .expect("chat 10 still listed");
        assert_eq!(row.preview, Preview::Text("See you tomorrow".into()));
        assert!(row.date > 1, "fresh date, got {}", row.date);
    }

    #[tokio::test]
    async fn a_resync_live_event_refetches_dialog_rows() {
        // The bridge emits Resync when the td-core layer (below the
        // worker's own broadcast) drops updates; the worker must treat
        // it exactly like a local broadcast lag.
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        worker.state.apply(Delta::Chats(vec![stale_chat_10()]));

        worker.live_event(LiveEvent::Resync).await;

        let row = worker
            .state
            .chats
            .iter()
            .find(|chat| chat.id == 10)
            .expect("chat 10 still listed");
        assert_eq!(row.preview, Preview::Text("See you tomorrow".into()));
    }

    #[tokio::test]
    async fn server_position_events_set_the_dialog_order_not_arrival_order() {
        // T20 redesign: dialog order comes from the server's own
        // ChatPosition events applied to State, never from guessing at
        // message arrival (the removed order-bump heuristic ordered a
        // sync burst by arrival, not by the server). A new message
        // refreshes preview/date but leaves order alone; the position
        // event that accompanies it moves the row.
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let pinned = crate::model::Chat {
            id: 9,
            pinned: true,
            order: 1_000,
            date: 100,
            ..stale_chat_10()
        };
        let mut friday_top = stale_chat_10();
        friday_top.order = 500;
        friday_top.date = 1_797_000_000;
        let mut quiet = stale_chat_10();
        quiet.id = 11;
        quiet.order = 400;
        quiet.date = 1_797_000_000;
        worker
            .state
            .apply(Delta::Chats(vec![pinned, friday_top, quiet]));
        assert_eq!(
            worker
                .state
                .chats
                .iter()
                .map(|chat| chat.id)
                .collect::<Vec<_>>(),
            vec![9, 10, 11]
        );

        worker
            .live_event(LiveEvent::NewMessage(Message {
                id: 77,
                chat_id: 11,
                sender_id: 2,
                sender_name: "Grace".into(),
                sender_color: 0x52_88_c1,
                text: "sunday hello".into(),
                rich_text: None,
                detail: None,
                date: 1_797_200_000,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_duration: 0,
                author_signature: String::new(),
                media_dimensions: None,
                media_path: None,
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                reactions: Vec::new(),
            }))
            .await;

        // The message alone does not reorder: preview/date move, the
        // server order (and therefore the row position) does not.
        let ids: Vec<i64> = worker.state.chats.iter().map(|chat| chat.id).collect();
        assert_eq!(ids, vec![9, 10, 11], "arrival alone must not reorder");
        let row = worker
            .state
            .chats
            .iter()
            .find(|chat| chat.id == 11)
            .expect("chat 11 listed");
        assert_eq!(row.preview, Preview::Text("sunday hello".into()));
        assert_eq!(row.date, 1_797_200_000);
        assert_eq!(row.order, 400, "order waits for the position event");

        // The server position event moves the row (below pinned 9).
        worker
            .live_event(LiveEvent::ChatPosition(crate::model::ChatPositionPatch {
                chat_id: 11,
                list: crate::model::ChatListKind::Main,
                order: 600,
                pinned: false,
            }))
            .await;
        let ids: Vec<i64> = worker.state.chats.iter().map(|chat| chat.id).collect();
        assert_eq!(ids, vec![9, 11, 10], "server order 600 lifts chat 11");

        // A later position for chat 10 wins over arrival order.
        worker
            .live_event(LiveEvent::ChatPosition(crate::model::ChatPositionPatch {
                chat_id: 10,
                list: crate::model::ChatListKind::Main,
                order: 700,
                pinned: false,
            }))
            .await;
        let ids: Vec<i64> = worker.state.chats.iter().map(|chat| chat.id).collect();
        assert_eq!(ids, vec![9, 10, 11], "server order 700 lifts chat 10 back");
    }

    #[tokio::test]
    async fn a_zero_order_position_removes_the_chat_from_that_list() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let mut archived = stale_chat_10();
        archived.archived = true;
        archived.order = 300;
        archived.server_folders = vec![1];
        archived.folders = vec![1];
        worker.state.apply(Delta::Chats(vec![archived]));

        worker
            .live_event(LiveEvent::ChatPosition(crate::model::ChatPositionPatch {
                chat_id: 10,
                list: crate::model::ChatListKind::Archive,
                order: 0,
                pinned: false,
            }))
            .await;

        let row = &worker.state.chats[0];
        assert!(!row.archived, "order 0 leaves the archive list");
        assert!(!row.server_folders.contains(&1), "archive membership gone");
        assert!(!row.folders.contains(&1), "derived folders follow");
    }

    #[tokio::test]
    async fn folder_badges_follow_membership_and_keep_window_message_totals() {
        use crate::model::{ChatListKind, Folder};
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        let mut ui = State::new();
        worker.apply(Delta::Folders(vec![
            Folder::default(),
            Folder {
                id: 2,
                groups: true,
                ..Folder::default()
            },
        ]));
        let mut row = stale_chat_10();
        row.unread = 100;
        worker.apply(Delta::Chats(vec![row]));
        for (messages, member, expected) in
            [(100, true, [1, 1]), (7, false, [1, 0]), (0, true, [0, 0])]
        {
            worker
                .live_event(LiveEvent::ChatListMembership {
                    chat_id: 10,
                    list: ChatListKind::Folder(2),
                    added: member,
                })
                .await;
            worker
                .live_event(LiveEvent::ChatReadInbox {
                    chat_id: 10,
                    unread_count: messages,
                })
                .await;
            while let Ok(delta) = deltas.try_recv() {
                ui.apply(delta);
            }
            assert_eq!(ui.unread_total, messages);
            assert_eq!(ui.chats[0].unread, messages);
            assert_eq!([ui.folders[0].unread, ui.folders[1].unread], expected);
        }
    }

    #[tokio::test]
    async fn a_read_inbox_event_sets_the_unread_count_authoritatively() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let mut row = stale_chat_10();
        row.unread = 5;
        worker.state.apply(Delta::Chats(vec![row]));

        worker
            .live_event(LiveEvent::ChatReadInbox {
                chat_id: 10,
                unread_count: 2,
            })
            .await;
        assert_eq!(unread_of(&worker, 10), Some(2), "server count, not a guess");

        worker
            .live_event(LiveEvent::ChatReadInbox {
                chat_id: 10,
                unread_count: 0,
            })
            .await;
        assert_eq!(unread_of(&worker, 10), Some(0));
    }

    #[tokio::test]
    async fn a_last_message_event_updates_preview_and_positions_together() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let mut top = stale_chat_10();
        top.order = 500;
        let mut quiet = stale_chat_10();
        quiet.id = 11;
        quiet.order = 400;
        worker.state.apply(Delta::Chats(vec![top, quiet]));

        worker
            .live_event(LiveEvent::ChatLastMessage {
                chat_id: 11,
                preview: Preview::Text("see you soon".into()),
                date: 1_797_300_000,
                preview_outgoing: false,
                positions: vec![crate::model::ChatPositionPatch {
                    chat_id: 11,
                    list: crate::model::ChatListKind::Main,
                    order: 900,
                    pinned: false,
                }],
            })
            .await;

        let ids: Vec<i64> = worker.state.chats.iter().map(|chat| chat.id).collect();
        assert_eq!(
            ids,
            vec![11, 10],
            "position in the same event lifts the row"
        );
        let row = worker
            .state
            .chats
            .iter()
            .find(|chat| chat.id == 11)
            .expect("chat 11 listed");
        assert_eq!(row.preview, Preview::Text("see you soon".into()));
        assert_eq!(row.date, 1_797_300_000);
        assert_eq!(row.order, 900);
    }

    #[tokio::test]
    async fn a_new_chat_event_inserts_its_row_in_server_order() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let mut top = stale_chat_10();
        top.order = 500;
        let mut quiet = stale_chat_10();
        quiet.id = 11;
        quiet.order = 400;
        worker.state.apply(Delta::Chats(vec![top, quiet]));
        let mut fresh = stale_chat_10();
        fresh.id = 12;
        fresh.title = "Newcomer".into();
        fresh.order = 450;

        worker.live_event(LiveEvent::NewChat(fresh)).await;

        let ids: Vec<i64> = worker.state.chats.iter().map(|chat| chat.id).collect();
        assert_eq!(
            ids,
            vec![10, 12, 11],
            "inserted by server order, not appended"
        );
    }

    #[tokio::test]
    async fn a_lagged_live_stream_refetches_the_open_chat_history() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);

        // Nothing selected: recovery still runs (dialog refetch) and
        // must not panic.
        worker.recover_after_lag().await;

        worker.state.apply(Delta::Selected(Some(10)));
        worker.state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![Message {
                id: 1,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0x52_88_c1,
                text: "stale".into(),
                rich_text: None,
                detail: None,
                date: 1,
                outgoing: false,
                state: SendState::Sent,
                reply: None,
                media: None,
                media_duration: 0,
                author_signature: String::new(),
                media_dimensions: None,
                media_path: None,
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                reactions: Vec::new(),
            }],
            prepend: false,
        });

        worker.recover_after_lag().await;

        let feed = &worker.state.messages[&10];
        assert!(feed.len() > 1, "history was refetched: {feed:?}");
        assert!(feed.iter().all(|message| message.id > 0));
    }

    #[tokio::test]
    async fn muting_a_chat_updates_its_row_after_the_client_confirms() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        worker.state.apply(Delta::Chats(vec![crate::model::Chat {
            id: 10,
            title: "Ada".into(),
            kind: crate::model::ChatKind::Private,
            private_user_id: None,
            is_contact: false,
            is_bot: false,
            initials: "A".into(),
            color: 0x52_88_c1,
            avatar: None,
            preview: Preview::Text(String::new()),
            preview_outgoing: false,
            preview_read: false,
            verified: false,
            date: 0,
            unread: 0,
            pinned: false,
            order: 0,
            muted: false,
            archived: false,
            unread_mark: false,
            online: false,
            draft: String::new(),
            folders: vec![0],
            server_folders: Vec::new(),
            has_photo: true,
        }]));

        worker
            .handle(UserAction::SetMuted {
                chat: 10,
                muted: true,
            })
            .await;
        assert!(worker.state.chats[0].muted);

        worker
            .handle(UserAction::SetMuted {
                chat: 10,
                muted: false,
            })
            .await;
        assert!(!worker.state.chats[0].muted);
    }

    #[tokio::test]
    async fn a_direct_response_with_a_local_id_does_not_duplicate_an_acked_row() {
        // TDLib's sendMessage response carries a local id; the live
        // ack already landed on the server id. finish_send must keep
        // the server row instead of inserting the local-id copy.
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);
        let optimistic = Message {
            id: -99,
            chat_id: 10,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0x52_88_c1,
            text: "hi".into(),
            rich_text: None,
            detail: None,
            date: 1,
            outgoing: true,
            state: SendState::Sending,
            reply: None,
            media: None,
            media_duration: 0,
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            random_id: 99,
            views: 0,
            author_signature: String::new(),
            reactions: Vec::new(),
        };
        let mut acked = optimistic.clone();
        acked.id = 50;
        acked.state = SendState::Sent;
        worker.state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![acked],
            prepend: false,
        });

        worker.finish_send(SendOutcome {
            message: optimistic,
            result: Ok(crate::client::Acknowledgement { id: 77, date: 2 }),
        });

        let feed = &worker.state.messages[&10];
        assert_eq!(feed.len(), 1, "one row survives: {feed:?}");
        assert_eq!(feed[0].id, 50, "the server id wins over the local id");
        assert_eq!(feed[0].state, SendState::Sent);
    }

    #[tokio::test]
    async fn bootstrap_does_not_run_storage_optimization() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);

        worker.handle(UserAction::Bootstrap).await;

        assert!(
            mock.optimize_calls().is_empty(),
            "first run is ~60s after bootstrap"
        );
        assert!(worker.storage.periodic.is_some(), "timer armed for later");
        assert_eq!(
            worker.state.me.as_ref().map(|me| me.username.as_str()),
            Some("mockme"),
            "bootstrap fetches the own profile via me()"
        );
    }

    #[tokio::test]
    async fn storage_step_failure_is_reported_once() {
        let mock = MockTg::new();
        mock.fail_optimize();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.arm_storage();
        let now = worker.storage.periodic.expect("armed");
        worker.storage_tick(now);
        let result = worker.storage.jobs.join_next().await.expect("failed scan");
        assert!(matches!(result, Ok(storage::Outcome::Optimized(Err(_)))));
        worker.finish_storage(result, now);
        worker.storage_tick(now);
        assert!(worker.storage.jobs.is_empty());
        assert_eq!(
            mock.optimize_calls().len(),
            1,
            "no retry loop inside one step"
        );
    }

    #[tokio::test]
    async fn logout_cancels_the_storage_timer() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);

        worker.arm_storage();
        assert!(worker.storage.periodic.is_some());
        worker.handle(UserAction::Logout).await;
        assert!(
            worker.storage.periodic.is_none(),
            "timer cancelled on logout"
        );
    }

    #[tokio::test]
    async fn saved_messages_survive_live_refresh_and_are_searchable_by_both_names() {
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.bootstrap().await;
        let own = mock
            .chats()
            .await
            .unwrap()
            .into_iter()
            .find(|row| row.id == 14)
            .unwrap();
        assert_eq!(own.kind, ChatKind::Private);
        worker.live_event(LiveEvent::NewChat(own)).await;
        worker
            .live_event(LiveEvent::Presence {
                chat_id: 14,
                online: true,
            })
            .await;
        let row = worker.state.chats.iter().find(|row| row.id == 14).unwrap();
        assert_eq!(row.kind, ChatKind::Saved);
        assert!(!row.online);
        for (epoch, query) in [(1, "Saved"), (2, "Избранное")] {
            worker
                .handle(UserAction::SetQuery {
                    query: query.into(),
                    epoch,
                })
                .await;
            let result = worker.search_task.join_next().await.unwrap().unwrap();
            worker.finish_search(result);
            assert_eq!(worker.state.visible_chat_rows().next().unwrap().id, 14);
            let hits = &worker.state.search;
            assert_eq!((hits[0].chat_id, hits[0].message_id), (14, None));
            assert_eq!(hits[0].title, "Saved Messages");
        }
    }

    #[tokio::test]
    async fn search_includes_hits_from_the_open_chat() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        while deltas.try_recv().is_ok() {}

        worker
            .handle(UserAction::SetQuery {
                query: "message".into(),
                epoch: 1,
            })
            .await;

        let result = worker.search_task.join_next().await.unwrap().unwrap();
        worker.finish_search(result);
        let mut hits = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            if let Delta::Search { hits: found, .. } = delta {
                hits = found;
            }
        }
        assert!(hits
            .iter()
            .any(|hit| hit.chat_id == 10 && hit.message_id.is_some()));
    }

    #[tokio::test]
    async fn a_reply_for_another_chat_is_ignored() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        while deltas.try_recv().is_ok() {}

        worker.handle(UserAction::Reply { chat: 11, id: 5 }).await;
        assert_eq!(worker.state.reply_to, None);

        worker.handle(UserAction::Reply { chat: 10, id: 5 }).await;
        assert_eq!(worker.state.reply_to, Some(5));
    }

    #[tokio::test]
    async fn a_later_dialog_page_is_appended_and_opens_the_first_chat() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        let page = mock.chats().await.expect("fixture chats");

        worker.live_event(LiveEvent::DialogPage(page)).await;

        assert_eq!(worker.state.chats.len(), 6);
        assert_eq!(worker.state.selected, Some(10));
    }

    #[test]
    fn group_sender_avatar_requests_are_unique_and_skip_cached_senders() {
        let messages = vec![
            message(1, -100, 2, false),
            message(2, -100, 2, false),
            message(3, -100, 3, false),
        ];
        let targets =
            group_sender_avatar_targets(&messages, -100, Some(ChatKind::Group), &HashMap::new());

        assert_eq!(
            targets,
            vec![AvatarTarget::Sender(3), AvatarTarget::Sender(2)]
        );
        let cached = HashMap::from([(
            2,
            Arc::new(RasterImage {
                width: 1,
                height: 1,
                rgba: Arc::from([1_u8, 2, 3, 4]),
            }),
        )]);
        assert_eq!(
            group_sender_avatar_targets(&messages, -100, Some(ChatKind::Group), &cached),
            vec![AvatarTarget::Sender(3)]
        );
        assert_eq!(
            group_sender_avatar_targets(&messages, -100, Some(ChatKind::Private), &HashMap::new())
                .len(),
            0
        );
    }

    #[test]
    fn non_user_senders_never_become_sender_avatar_targets() {
        // Channel/chat senders carry a negative chat id (or 0); only a real
        // user id may become an `AvatarTarget::Sender` for `get_user`.
        let messages = vec![
            message(1, -100, -1_001_999, false),
            message(2, -100, 0, false),
            message(3, -100, -5, false),
            message(4, -100, 7, false),
        ];

        assert_eq!(
            group_sender_avatar_targets(&messages, -100, Some(ChatKind::Group), &HashMap::new()),
            vec![AvatarTarget::Sender(7)]
        );
        let only_channels = vec![message(1, -100, -1_001_999, false)];
        assert_eq!(
            group_sender_avatar_targets(
                &only_channels,
                -100,
                Some(ChatKind::Group),
                &HashMap::new()
            )
            .len(),
            0
        );
    }

    #[test]
    fn avatar_queue_drops_non_user_senders_but_keeps_chats_and_users() {
        assert_eq!(
            valid_avatar_targets(vec![
                AvatarTarget::Sender(-1_001_999),
                AvatarTarget::Sender(0),
                AvatarTarget::Sender(7),
                AvatarTarget::Chat(-1_001_999),
            ]),
            vec![AvatarTarget::Sender(7), AvatarTarget::Chat(-1_001_999)]
        );
        // An all-invalid batch filters to empty, so `request_avatars`
        // returns before calling the client (no spurious warn).
        assert_eq!(
            valid_avatar_targets(vec![AvatarTarget::Sender(-1)]).len(),
            0
        );
    }

    fn message(id: i64, chat_id: i64, sender_id: i64, outgoing: bool) -> Message {
        Message {
            id,
            chat_id,
            sender_id,
            sender_name: format!("Sender {sender_id}"),
            sender_color: 0,
            text: String::new(),
            rich_text: None,
            detail: None,
            date: id,
            outgoing,
            state: SendState::Sent,
            reply: None,
            media: None,
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            random_id: 0,
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
            reactions: Vec::new(),
        }
    }

    #[tokio::test]
    async fn login_proxy_selection_survives_bootstrap() {
        use crate::model::{ProxySpec, ProxySpecKind};
        let mock = MockTg::new();
        let (_tx, rx) = mpsc::unbounded_channel();
        let (out, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
        worker.handle(UserAction::SetAutoSwitch(true)).await;
        worker
            .handle(UserAction::AddProxy {
                spec: ProxySpec {
                    kind: ProxySpecKind::Socks5,
                    host: "example.org".into(),
                    port: 1080,
                    username: String::new(),
                    password: String::new(),
                    secret: String::new(),
                },
            })
            .await;
        let chosen = worker.state.proxy_settings;
        assert_eq!(chosen.mode, ProxyMode::Custom(worker.state.proxies[0].id));
        assert!(chosen.auto_switch);
        while deltas.try_recv().is_ok() {}
        worker.handle(UserAction::RefreshProxies).await;
        worker
            .handle(UserAction::LoginPassword("fixture".into()))
            .await;
        assert_eq!(worker.state.login, LoginStep::LoggedIn);
        assert_eq!(worker.state.proxy_settings, chosen);
        while let Ok(delta) = deltas.try_recv() {
            if let Delta::ProxySettings(settings) = delta {
                assert_eq!(settings, chosen);
            }
        }
    }

    #[tokio::test]
    async fn proxy_checks_keep_distinct_entries_and_ignore_old_results() {
        use crate::model::{ProxyCheck, ProxySpec, ProxySpecKind};
        let mock = MockTg::new();
        let mut worker = Worker::new(
            mock.clone(),
            mock.subscribe(),
            mpsc::unbounded_channel().1,
            mpsc::unbounded_channel().0,
        );
        for username in ["first", "second"] {
            worker
                .handle(UserAction::AddProxy {
                    spec: ProxySpec {
                        kind: ProxySpecKind::Socks5,
                        host: "example.org".into(),
                        port: 1080,
                        username: username.into(),
                        password: String::new(),
                        secret: String::new(),
                    },
                })
                .await;
        }
        assert_eq!(worker.state.proxies.len(), 2);
        let first = worker.state.proxies[0].id;
        let second = worker.state.proxies[1].id;
        assert_ne!(first, second);
        assert!(worker.state.proxies[1].enabled);
        worker
            .handle(UserAction::SetProxyEnabled {
                id: first,
                enabled: true,
            })
            .await;
        assert!(worker.state.proxies[0].enabled && !worker.state.proxies[1].enabled);
        worker
            .handle(UserAction::EditProxy {
                id: second,
                keep_auth: false,
                spec: ProxySpec {
                    kind: ProxySpecKind::Http,
                    host: "offline.invalid".into(),
                    port: 8080,
                    username: String::new(),
                    password: String::new(),
                    secret: String::new(),
                },
            })
            .await;
        assert_eq!(worker.state.proxies[1].kind, "HTTP");
        assert_eq!(worker.state.proxies[1].id, second);
        assert!(worker.state.proxies[0].enabled && !worker.state.proxies[1].enabled);
        worker
            .handle(UserAction::SetProxyEnabled {
                id: second,
                enabled: true,
            })
            .await;
        worker.handle(UserAction::SetAutoSwitch(true)).await;
        worker
            .live_event(LiveEvent::Disconnected("offline".into()))
            .await;
        while let Some(Ok((id, check))) = worker.proxy_checks.join_next().await {
            worker.apply(Delta::ProxyChecked { id, check });
        }
        assert_eq!(worker.state.proxies[1].check, ProxyCheck::Unavailable);
        worker.recover_proxy().await;
        assert_eq!(
            worker.state.proxy_settings.mode,
            crate::proxy::ProxyMode::Custom(first)
        );
        worker.live_event(LiveEvent::Connected).await;
        assert!(worker.state.proxy_connected);
        worker
            .handle(UserAction::SetProxyEnabled {
                id: first,
                enabled: true,
            })
            .await;
        assert!(worker.state.proxy_connected);
        worker.handle(UserAction::RemoveProxy { id: first }).await;
        assert!(worker.state.proxies[0].enabled);
        assert!(worker
            .state
            .proxies
            .iter()
            .all(|p| p.check == ProxyCheck::Checking));
        worker.handle(UserAction::RemoveProxy { id: second }).await;
        while let Some(Ok((id, check))) = worker.proxy_checks.join_next().await {
            worker.apply(Delta::ProxyChecked { id, check });
        }
        assert_eq!(worker.state.proxies.len(), 1);
        assert!(matches!(
            worker.state.proxies[0].check,
            ProxyCheck::Available(_)
        ));
        worker.handle(UserAction::DisableProxies).await;
        assert!(!worker.state.proxies[0].enabled);
    }

    fn fixture() -> (
        MockTg,
        mpsc::UnboundedSender<UserAction>,
        mpsc::UnboundedReceiver<Delta>,
    ) {
        let mock = MockTg::new();
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        tokio::spawn(async move { worker.run().await });
        (mock, action_tx, delta_rx)
    }

    #[tokio::test]
    async fn ui_actions_are_applied_before_live_events() {
        let mock = MockTg::new();
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        // Queue both sources before the worker starts, so the biased select
        // alone decides the order.
        let _ = mock.incoming(10, "live");
        action_tx
            .send(UserAction::ToggleEmoji)
            .expect("action queued");
        tokio::spawn(async move { worker.run().await });
        let first = tokio::time::timeout(std::time::Duration::from_secs(2), delta_rx.recv())
            .await
            .expect("delta arrived")
            .expect("delta");
        assert_eq!(first, Delta::EmojiToggle);
    }

    #[tokio::test]
    async fn failed_dialog_bootstrap_offers_connection_retry() {
        let mock = MockTg::new();
        mock.fail_dialogs();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        assert!(matches!(worker.state.login, LoginStep::Failed(_)));
        assert!(matches!(worker.state.status, Status::Error(_)));
        assert!(!worker.state.loading);
    }

    #[tokio::test]
    async fn sign_in_failure_keeps_the_step_and_success_loads_the_dialogs() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker
            .handle(UserAction::LoginPhone("fixture".into()))
            .await;
        worker.handle(UserAction::LoginCode(String::new())).await;
        assert!(matches!(worker.state.login, LoginStep::Code { .. }));
        assert!(matches!(
            deltas.try_recv(),
            Ok(Delta::Login(LoginStep::Code { .. }))
        ));
        assert!(matches!(deltas.try_recv(), Ok(Delta::LoginError(_))));
        worker.handle(UserAction::LoginCode("fixture".into())).await;
        worker
            .handle(UserAction::LoginPassword("fixture".into()))
            .await;
        assert_eq!(worker.state.login, LoginStep::LoggedIn);
        assert!(!worker.state.chats.is_empty());
    }

    #[tokio::test]
    async fn failed_send_retries_then_edits_and_deletes_the_same_message() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        mock.set_flood(true);
        worker
            .handle(UserAction::Send {
                chat: 10,
                text: "original".into(),
                reply_to: None,
            })
            .await;
        let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), worker.sends.recv())
            .await
            .expect("send completes")
            .expect("send outcome");
        worker.finish_send(outcome);
        let failed = worker
            .state
            .open_messages()
            .last()
            .expect("failed row")
            .clone();
        assert_eq!(failed.state, SendState::Failed);
        mock.set_flood(false);
        // Reconnect replaces the worker; the UI hands back its unsent rows.
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        worker
            .handle(UserAction::RestoreUnsent(vec![failed.clone()]))
            .await;
        worker.handle(UserAction::SelectChat(10)).await;
        worker
            .handle(UserAction::Retry {
                chat: 10,
                id: failed.id,
            })
            .await;
        let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), worker.sends.recv())
            .await
            .expect("retry completes")
            .expect("retry outcome");
        worker.finish_send(outcome);
        let sent = worker.state.open_messages().last().expect("accepted row");
        let id = sent.id;
        assert!(id > 0);
        assert_eq!(sent.random_id, failed.random_id);
        worker.handle(UserAction::SelectChat(10)).await;
        worker.handle(UserAction::BeginEdit { chat: 10, id }).await;
        worker
            .handle(UserAction::Edit {
                chat: 10,
                id,
                text: "edited".into(),
            })
            .await;
        assert_eq!(
            worker
                .state
                .open_messages()
                .last()
                .expect("edited row")
                .text,
            "edited"
        );
        worker.handle(UserAction::SelectChat(11)).await;
        worker
            .handle(UserAction::Delete {
                chat: 10,
                id,
                revoke: true,
            })
            .await;
        assert!(mock
            .history(10, i64::MAX, HISTORY_CAP)
            .await
            .expect("history")
            .iter()
            .all(|message| message.id != id));
        assert_eq!(worker.state.selected, Some(11));
    }

    #[tokio::test]
    async fn an_edit_confirmed_before_a_chat_switch_is_still_sent() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        worker.handle(UserAction::SelectChat(10)).await;
        let own10 = worker
            .state
            .open_messages()
            .iter()
            .find(|row| row.outgoing && row.id > 0)
            .expect("own row in chat 10")
            .id;
        worker
            .handle(UserAction::BeginEdit {
                chat: 10,
                id: own10,
            })
            .await;
        worker.handle(UserAction::SelectChat(11)).await;
        // Fixture ids restart per chat; pick a different one so the global
        // editing id cannot alias the message being edited in chat 10.
        let own11 = worker
            .state
            .open_messages()
            .iter()
            .find(|row| row.outgoing && row.id > 0 && row.id != own10)
            .expect("own row in chat 11")
            .id;
        worker
            .handle(UserAction::BeginEdit {
                chat: 11,
                id: own11,
            })
            .await;
        worker
            .handle(UserAction::Edit {
                chat: 10,
                id: own10,
                text: "edited after switch".into(),
            })
            .await;
        let history = mock
            .history(10, i64::MAX, HISTORY_CAP)
            .await
            .expect("history");
        let edited = history
            .iter()
            .find(|row| row.id == own10)
            .expect("edited row in mock");
        assert_eq!(edited.text, "edited after switch");
        let shown = worker
            .state
            .messages
            .get(&10)
            .and_then(|feed| feed.iter().find(|row| row.id == own10))
            .expect("edited row in state");
        assert_eq!(shown.text, "edited after switch");
        assert!(shown.edited);
        assert_eq!(worker.state.selected, Some(11));
        // The confirmed edit for chat 10 must not clobber the new edit session.
        assert_eq!(worker.state.editing, Some(own11));
    }

    #[tokio::test]
    async fn an_edit_for_a_message_absent_from_the_captured_chat_is_dropped() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        worker.handle(UserAction::SelectChat(10)).await;
        while deltas.try_recv().is_ok() {}
        let before = mock
            .history(10, i64::MAX, HISTORY_CAP)
            .await
            .expect("history");
        worker
            .handle(UserAction::Edit {
                chat: 10,
                id: 999_999,
                text: "nope".into(),
            })
            .await;
        let after = mock
            .history(10, i64::MAX, HISTORY_CAP)
            .await
            .expect("history");
        assert_eq!(before, after);
        assert!(worker
            .state
            .messages
            .get(&10)
            .is_some_and(|feed| feed.iter().all(|row| row.text != "nope")));
        let mut seen = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            seen.push(delta);
        }
        assert!(!seen.iter().any(|delta| matches!(delta, Delta::Toast(_))));
    }

    #[tokio::test]
    async fn a_406_from_login_phone_emits_no_login_error_or_toast() {
        let mock = MockTg::new();
        mock.fail_with_406();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker
            .handle(UserAction::LoginPhone("fixture".into()))
            .await;
        assert_ne!(worker.state.login, LoginStep::LoggedIn);
        let mut seen = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            seen.push(delta);
        }
        assert!(!seen
            .iter()
            .any(|delta| matches!(delta, Delta::LoginError(_) | Delta::Toast(_))));
    }

    #[tokio::test]
    async fn reported_errors_redact_absolute_paths() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock, live, action_rx, delta_tx);

        worker.report_error(
            "Send failed",
            &anyhow::anyhow!(r"open C:\Users\zam\cache\file.png: denied"),
        );

        let mut toast = None;
        while let Ok(delta) = deltas.try_recv() {
            if let Delta::Toast(text) = delta {
                toast = Some(text);
            }
        }
        let toast = toast.expect("a toast was emitted");
        assert!(toast.contains("<path>"), "{toast}");
        assert!(!toast.contains("zam"), "{toast}");
    }

    #[tokio::test]
    async fn a_406_from_bootstrap_emits_no_status_error() {
        let mock = MockTg::new();
        mock.fail_with_406();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        assert!(matches!(worker.state.login, LoginStep::Failed(_)));
        assert!(!matches!(worker.state.status, Status::Error(_)));
        assert!(!worker.state.loading);
        let mut seen = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            seen.push(delta);
        }
        assert!(!seen
            .iter()
            .any(|delta| matches!(delta, Delta::Status(Status::Error(_)))));
    }

    #[tokio::test]
    async fn a_typed_tdlib_406_from_login_phone_emits_no_login_error() {
        let mock = MockTg::new();
        mock.fail_with_td_406();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker
            .handle(UserAction::LoginPhone("fixture".into()))
            .await;
        assert_ne!(worker.state.login, LoginStep::LoggedIn);
        let mut seen = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            seen.push(delta);
        }
        assert!(!seen
            .iter()
            .any(|delta| matches!(delta, Delta::LoginError(_) | Delta::Toast(_))));
    }

    #[tokio::test]
    async fn a_typed_tdlib_406_from_bootstrap_emits_no_status_error() {
        let mock = MockTg::new();
        mock.fail_with_td_406();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        assert!(matches!(worker.state.login, LoginStep::Failed(_)));
        assert!(!matches!(worker.state.status, Status::Error(_)));
        let mut seen = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            seen.push(delta);
        }
        assert!(!seen
            .iter()
            .any(|delta| matches!(delta, Delta::Status(Status::Error(_)))));
    }

    #[tokio::test]
    async fn a_406_from_full_photo_request_emits_no_full_photo_failed() {
        let mock = MockTg::new();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        worker.handle(UserAction::Bootstrap).await;
        worker.handle(UserAction::SelectChat(10)).await;
        let message_id = worker.state.open_messages().first().expect("loaded row").id;
        while deltas.try_recv().is_ok() {}
        mock.fail_with_406();
        worker
            .handle(UserAction::RequestFullPhoto {
                chat: 10,
                message_id,
            })
            .await;
        let mut seen = Vec::new();
        while let Ok(delta) = deltas.try_recv() {
            seen.push(delta);
        }
        assert!(!seen
            .iter()
            .any(|delta| matches!(delta, Delta::FullPhotoFailed { .. })));
    }

    #[tokio::test]
    async fn forwarding_keeps_the_text_and_lands_in_the_destination_chat() {
        let mock = MockTg::new();
        let live = mock.subscribe();
        let (_actions, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, _deltas) = mpsc::unbounded_channel();
        let mut worker = Worker::new(mock.clone(), live, action_rx, delta_tx);
        worker.handle(UserAction::SelectChat(10)).await;
        let source = worker.state.open_messages()[0].clone();

        worker
            .handle(UserAction::Forward {
                from: 10,
                ids: vec![source.id],
                to: 11,
            })
            .await;

        let forwarded = mock
            .history(11, i64::MAX, 100)
            .await
            .expect("destination history");
        assert!(forwarded
            .iter()
            .any(|message| message.text == source.text && message.chat_id == 11));
        assert!(worker
            .state
            .messages
            .get(&11)
            .is_some_and(|feed| feed.iter().any(|message| message.text == source.text)));
    }

    #[tokio::test]
    async fn optimistic_send_is_acknowledged() {
        let (_mock, actions, mut deltas) = fixture();
        actions.send(UserAction::SelectChat(10)).expect("queued");
        for _ in 0..8 {
            let delta = tokio::time::timeout(std::time::Duration::from_secs(2), deltas.recv())
                .await
                .expect("history delta")
                .expect("open");
            if matches!(delta, Delta::Messages { .. }) {
                break;
            }
        }
        actions
            .send(UserAction::Send {
                chat: 10,
                text: "hi".into(),
                reply_to: None,
            })
            .expect("queued");
        let mut saw_sending = false;
        let mut acknowledged = false;
        for _ in 0..8 {
            let delta = tokio::time::timeout(std::time::Duration::from_secs(2), deltas.recv())
                .await
                .expect("delta")
                .expect("open");
            if let Delta::MessageUpsert(message) = delta {
                if message.state == SendState::Sending {
                    saw_sending = true;
                }
                if message.state == SendState::Sent {
                    assert!(message.id > 0);
                    acknowledged = true;
                    break;
                }
            }
        }
        assert!(saw_sending && acknowledged);
    }
}
