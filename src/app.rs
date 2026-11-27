//! Application layer: owns the UI event loop and drives login steps in tokio.
//! The UI never calls grammers; it only exchanges channel messages.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use grammers_client::client::DialogIter;
use slint::{ComponentHandle as _, Timer, TimerMode};
use tokio::sync::{mpsc, RwLock};

mod attachments;
mod conversations;
mod drafts;
mod history;
mod logout;
mod organization;
mod outbox;
pub(crate) mod report;
mod requests;
mod search;
pub(crate) mod settings;
mod typing;

use crate::tg::auth::resolve_session_path;
use crate::tg::local_index::LocalIndex;
use crate::tg::updates::{self, LiveEvent, RECONNECT_DELAY};
use crate::tg::{
    downloader, AuthSession, AuthStep, Client, DialogInfo, FolderInfo, MessageInfo, PeerId,
    SearchHit,
};
use crate::ui::{self, AppEvent, AppWindow, UserAction};

/// How many conversations and messages to load per request.
const DIALOG_LIMIT: usize = 100;
const HISTORY_LIMIT: usize = 50;
const MAX_DIALOGS: usize = 1_000;
const MAX_HISTORY: usize = 500;
/// A bounded update queue applies backpressure while the worker awaits an RPC.
const LIVE_QUEUE_CAPACITY: usize = 64;
/// One frame at ~60 fps: live snapshots reach Slint without busy-polling.
const UI_POLL_INTERVAL: Duration = Duration::from_millis(16);

/// Id of the implicit "All chats" folder, present in every Telegram client.
pub const ALL_FOLDER_ID: i32 = 0;
/// Id used by the separate archived-chats button; not a server filter id.
pub const ARCHIVE_FOLDER_ID: i32 = -1;

/// Label for the implicit all-chats folder.
const ALL_FOLDER_TITLE: &str = "All chats";
/// Label for the separate archived-chats view.
const ARCHIVE_FOLDER_TITLE: &str = "Archived chats";

/// Owned connection inputs shared by the login worker and the update task.
#[derive(Debug, Clone)]
struct WorkerContext {
    api_id: i32,
    api_hash: String,
    session_path: PathBuf,
}

/// One finished media download, with its feed/lightbox role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaResult {
    /// Chat whose message requested the attachment.
    pub peer: PeerId,
    /// Server id of the message whose attachment was downloaded.
    pub msg_id: i32,
    /// Path of the cached image.
    pub path: PathBuf,
    pub pixels: Option<crate::tg::pixels::Pixels>,
    /// Whether this is the high-resolution copy for the lightbox.
    pub full: bool,
}

/// Channels shared between the UI thread and the tokio worker.
struct WorkerChannels {
    actions: mpsc::UnboundedReceiver<UserAction>,
    live: mpsc::Receiver<LiveEvent>,
    media: mpsc::UnboundedReceiver<MediaResult>,
    live_tx: mpsc::Sender<LiveEvent>,
    events: mpsc::UnboundedSender<AppEvent>,
    media_tx: mpsc::UnboundedSender<MediaResult>,
}

/// Minimal UI delta produced by one live message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogDelta {
    /// Visible sidebar index before the move, if the chat is in this folder.
    pub from: Option<usize>,
    /// Visible sidebar index after the move.
    pub to: Option<usize>,
    /// Preview of the last message after the update.
    pub preview: String,
    /// Unread counter after the update.
    pub unread: i32,
    /// `true` when the message belongs to the currently open chat.
    pub open_chat: bool,
    /// Selected row after the reordering, if a chat is open.
    pub selected: Option<usize>,
    /// `true` only when the selected row actually changed.
    pub selected_changed: bool,
    /// A filter started or stopped matching this dialog.
    pub refresh: Option<Vec<DialogInfo>>,
    /// Index of the evicted feed row before the new bubble is appended.
    pub evicted: Option<usize>,
}

/// How the open chat's feed changed after a message was received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageChange {
    /// The cached bubble already matched; nothing to repaint.
    None,
    /// A new bubble was appended.
    Append(MessageInfo),
    /// An existing bubble was replaced, e.g. optimistic copy by server copy.
    Replace {
        /// Row inside the open chat's message model.
        row: usize,
        /// Accepted message snapshot.
        message: MessageInfo,
    },
}

/// State that lives for the whole time the application is running.
///
/// Only the tokio worker writes to it; the Slint thread receives snapshots via
/// [`AppEvent`]. Keeping the [`AuthSession`] here means the authorized client
/// and its network runner are never dropped after a successful login.
#[derive(Default)]
pub struct AppState {
    session: Option<Arc<AuthSession>>,
    /// All conversations, sorted; the folder filter is applied when rendering.
    dialogs: Vec<DialogInfo>,
    /// Server-side cursor used to fetch the next page of older dialogs.
    dialog_iter: Option<DialogIter>,
    /// Whether Telegram reported that no further dialogs exist.
    dialogs_exhausted: bool,
    /// Guards against duplicate scroll-triggered page requests.
    dialogs_loading: bool,
    /// User chat filters, with the implicit "All chats" folder first.
    folders: Vec<FolderInfo>,
    unread_dirty: bool,
    /// Id of the selected sidebar folder (`0` = all, `-1` = archive).
    folder: i32,
    /// Row currently open in the chat pane, if any.
    selected: Option<usize>,
    /// Peer of the open chat; survives dialog-list reordering.
    selected_peer: Option<PeerId>,
    /// Messages shown in the open chat, appended to by live updates.
    messages: Vec<MessageInfo>,
    outbox: outbox::Outbox,
    /// Whether older history has more pages to load.
    history_exhausted: bool,
    /// Global search hits, indexed by the sidebar result row.
    search_results: Vec<SearchHit>,
    /// Query that produced [`Self::search_results`], used to debounce edits.
    search_query: String,
    historical: bool,
    /// Offline full-text index, created on first use.
    local_index: Option<Arc<LocalIndex>>,
    /// Current row of the j/k navigation cursor.
    vim_cursor: i32,
    /// The live update task is only spawned once per session.
    updates_started: bool,
    /// Handle kept so the task can be stopped when the window closes.
    updates_task: Option<tokio::task::JoinHandle<()>>,
    /// Join set cancellation drops downloads when their chat or session is closed.
    media_tasks: tokio::task::JoinSet<()>,
    full_photo: Option<(PeerId, i32, tokio::task::JoinHandle<()>)>,
}

/// How many messages of the previous chat remain cached after switching away.
const CACHED_CHAT_TAIL: usize = 50;

/// Move the Vim cursor inside the visible dialog list.
pub fn vim_move(current: i32, delta: i32, len: usize) -> i32 {
    if len == 0 {
        return 0;
    }
    (current + delta).clamp(0, len as i32 - 1)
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
    fn set_dialogs(&mut self, mut dialogs: Vec<DialogInfo>) {
        dialogs.truncate(MAX_DIALOGS);
        self.dialogs = dialogs;
        self.unread_dirty = true;
    }

    /// Install a fresh server-side cursor for a new dialog session.
    fn set_dialog_iter(&mut self, iter: DialogIter) {
        self.dialog_iter = Some(iter);
        self.dialogs_exhausted = false;
        self.dialogs_loading = false;
    }

    /// Take the cursor out while a page request is in flight.
    fn take_dialog_iter(&mut self) -> Option<DialogIter> {
        self.dialog_iter.take()
    }

    /// Put the cursor back and remember whether more pages remain.
    fn put_dialog_iter(&mut self, iter: DialogIter, exhausted: bool) {
        self.dialog_iter = Some(iter);
        self.dialogs_exhausted = exhausted;
        self.dialogs_loading = false;
    }

    /// Append unseen dialogs; returns only those visible in the active folder.
    fn merge_dialogs(&mut self, page: Vec<DialogInfo>) -> Vec<DialogInfo> {
        let mut added = Vec::new();
        for dialog in page {
            if self.dialogs.len() >= MAX_DIALOGS {
                self.dialogs_exhausted = true;
                break;
            }
            if self
                .dialogs
                .iter()
                .any(|known| known.peer.id == dialog.peer.id)
            {
                continue;
            }
            let visible = self.folder_matches(&dialog);
            self.dialogs.push(dialog.clone());
            self.unread_dirty = true;
            if visible {
                added.push(dialog);
            }
        }
        self.dialogs_exhausted |= self.dialogs.len() >= MAX_DIALOGS;
        added
    }

    /// Whether a conversation belongs in the selected folder.
    fn folder_matches(&self, dialog: &DialogInfo) -> bool {
        if self.folder == ALL_FOLDER_ID {
            return !dialog.is_archived;
        }
        if self.folder == ARCHIVE_FOLDER_ID {
            return dialog.is_archived;
        }
        let Some(folder) = self.folders.iter().find(|f| f.id == self.folder) else {
            return !dialog.is_archived;
        };
        organization::matches_folder(folder, dialog)
    }

    /// Look up a dialog in the currently visible folder by row index.
    fn dialog(&self, index: usize) -> Option<&DialogInfo> {
        self.visible_dialogs().nth(index)
    }

    /// Conversations shown in the selected folder.
    fn visible_dialogs(&self) -> impl Iterator<Item = &DialogInfo> {
        let folder = self.custom_folder();
        let pins = folder
            .into_iter()
            .flat_map(|folder| &folder.pinned_peers)
            .filter_map(|peer| {
                self.dialogs.iter().find(|dialog| {
                    organization::filter_peer(*peer, dialog) && self.folder_matches(dialog)
                })
            });
        let remainder = self.dialogs.iter().filter(move |dialog| {
            self.folder_matches(dialog)
                && !folder.is_some_and(|folder| organization::pinned(folder, dialog))
        });
        pins.chain(remainder)
    }

    fn custom_folder(&self) -> Option<&FolderInfo> {
        organization::is_custom_folder(self.folder)
            .then(|| self.folders.iter().find(|folder| folder.id == self.folder))
            .flatten()
    }

    fn dialog_snapshot(&self) -> Vec<DialogInfo> {
        let folder = self.custom_folder();
        self.visible_dialogs()
            .map(|dialog| {
                let mut dialog = dialog.clone();
                if let Some(folder) = folder {
                    dialog.is_pinned = organization::pinned(folder, &dialog);
                }
                dialog
            })
            .collect()
    }

    /// Replace the folder list loaded from Telegram.
    fn set_folders(&mut self, folders: Vec<FolderInfo>) {
        self.folders = folders;
        self.unread_dirty = true;
    }

    /// Change the active sidebar folder by its id.
    fn set_folder_id(&mut self, folder: i32) {
        self.folder = folder;
    }

    /// Status-bar label for the selected folder.
    fn folder_title(&self) -> String {
        if self.folder == ALL_FOLDER_ID {
            return ALL_FOLDER_TITLE.to_owned();
        }
        if self.folder == ARCHIVE_FOLDER_ID {
            return ARCHIVE_FOLDER_TITLE.to_owned();
        }
        self.folders
            .iter()
            .find(|folder| folder.id == self.folder)
            .map_or_else(
                || ALL_FOLDER_TITLE.to_owned(),
                |folder| folder.title.clone(),
            )
    }

    /// Re-resolve the open chat's row after a folder or list change.
    fn resolve_visible_selected(&mut self) {
        self.selected = self.selected_peer.and_then(|peer| {
            self.visible_dialogs()
                .position(|dialog| dialog.peer.id == peer)
        });
    }

    /// Currently open dialog row.
    fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Cached messages of the open chat.
    fn messages(&self) -> &[MessageInfo] {
        &self.messages
    }

    /// Keep only the tail of the previous chat's cached bubbles.
    fn trim_messages(&mut self, keep: usize) {
        if self.messages.len() > keep {
            let first = self.messages.len() - keep;
            self.messages.drain(..first);
        }
    }

    /// Oldest accepted message id currently loaded; the `offset_id` cursor.
    fn oldest_message_id(&self) -> Option<i32> {
        self.messages
            .iter()
            .filter(|message| message.id > 0)
            .map(|message| message.id)
            .min()
    }

    /// Prepend an older page without dropping messages already on screen.
    fn prepend_history(&mut self, mut older: Vec<MessageInfo>) -> Vec<MessageInfo> {
        let Some(offset_id) = self.oldest_message_id() else {
            return Vec::new();
        };
        let mut seen = HashSet::with_capacity(older.len());
        older.retain(|message| message.id > 0 && message.id < offset_id && seen.insert(message.id));
        let available = MAX_HISTORY.saturating_sub(self.messages.len());
        older.drain(..older.len().saturating_sub(available));
        self.messages.splice(..0, older.iter().cloned());
        older
    }

    /// Replace the cached global search results.
    fn set_search_results(&mut self, query: String, hits: Vec<SearchHit>) {
        self.search_query = query;
        self.search_results = hits;
    }

    /// Result clicked in the sidebar.
    fn search_result(&self, index: usize) -> Option<&SearchHit> {
        self.search_results.get(index)
    }

    /// Insert a dialog that was opened from search but is not in the cache yet.
    fn remember_dialog(&mut self, dialog: DialogInfo) {
        if self
            .dialogs
            .iter()
            .any(|cached| cached.peer.id == dialog.peer.id)
        {
            return;
        }
        self.dialogs.insert(0, dialog);
        self.dialogs.truncate(MAX_DIALOGS);
        self.unread_dirty = true;
    }

    /// Reset the unread badge for a chat that was just read.
    fn clear_unread(&mut self, peer: PeerId) {
        if let Some(dialog) = self
            .dialogs
            .iter_mut()
            .find(|dialog| dialog.peer.id == peer)
        {
            dialog.unread_count = 0;
            dialog.unread_mark = false;
            self.unread_dirty = true;
        }
    }

    /// Forget the open chat when it is filtered out of the current folder.
    fn close_chat(&mut self) {
        self.cancel_full_photo();
        self.historical = false;
        self.selected = None;
        self.selected_peer = None;
        self.trim_messages(CACHED_CHAT_TAIL);
    }

    /// Record the chat that was just opened and its loaded history.
    fn set_open(&mut self, index: usize, peer: PeerId, messages: Vec<MessageInfo>) {
        self.cancel_full_photo();
        self.historical = false;
        self.selected = Some(index);
        self.selected_peer = Some(peer);
        self.messages = messages;
        self.trim_messages(MAX_HISTORY);
        self.history_exhausted = false;
    }

    fn cancel_full_photo(&mut self) {
        if let Some((_, _, task)) = self.full_photo.take() {
            task.abort();
        }
    }

    /// Apply one message to the cached dialogs without any network call.
    ///
    /// A server echo of an optimistic or already-loaded message replaces the
    /// cached bubble instead of appending it. Returns the UI delta and the
    /// minimal feed change needed to repaint the open chat.
    fn apply_message(
        &mut self,
        peer: PeerId,
        message: &MessageInfo,
    ) -> Option<(DialogDelta, MessageChange)> {
        let from = self.dialogs.iter().position(|d| d.peer.id == peer)?;
        let visible_from = self.visible_dialogs().position(|d| d.peer.id == peer);
        let open_chat = self.selected_peer == Some(peer);

        let mut evicted = None;
        let change = if open_chat && !self.historical {
            let existing = self.messages.iter().position(|cached| {
                (message.id > 0 && cached.id == message.id)
                    || (message.random_id != 0 && cached.random_id == message.random_id)
            });
            match existing {
                Some(row) if self.messages[row] == *message => MessageChange::None,
                Some(row) => {
                    self.messages[row] = message.clone();
                    MessageChange::Replace {
                        row,
                        message: message.clone(),
                    }
                }
                None => {
                    if self.messages.len() >= MAX_HISTORY {
                        let row = self
                            .messages
                            .iter()
                            .position(|item| item.id > 0)
                            .unwrap_or(0);
                        self.messages.remove(row);
                        evicted = Some(row);
                    }
                    self.messages.push(message.clone());
                    if evicted.is_some() {
                        self.history_exhausted = true;
                    }
                    MessageChange::Append(message.clone())
                }
            }
        } else {
            MessageChange::None
        };

        let preview = message.text.clone();
        let old_unread = self.dialogs[from].unread_count;
        let unread = if message.is_outgoing
            || (open_chat && !self.historical && !matches!(change, MessageChange::Append(_)))
        {
            self.dialogs[from].unread_count
        } else {
            self.dialogs[from].unread_count.saturating_add(1)
        };
        self.dialogs[from].preview = preview.clone();
        self.dialogs[from].unread_count = unread;
        self.unread_dirty |= old_unread != unread;

        // Keep pinned chats above the freshly active one.
        let insert_at = if self.dialogs[from].is_pinned {
            from
        } else {
            self.dialogs.iter().take_while(|d| d.is_pinned).count()
        };
        if from != insert_at {
            let dialog = self.dialogs.remove(from);
            self.dialogs
                .insert(insert_at.min(self.dialogs.len()), dialog);
        }
        let old_selected = self.selected;
        self.resolve_visible_selected();
        let selected = self.selected;
        let visible_to = self
            .visible_dialogs()
            .position(|dialog| dialog.peer.id == peer);

        Some((
            DialogDelta {
                from: visible_from,
                to: visible_to,
                preview,
                unread,
                open_chat,
                selected,
                selected_changed: old_selected != selected,
                refresh: (visible_from.is_some() != visible_to.is_some())
                    .then(|| self.dialog_snapshot()),
                evicted,
            },
            change,
        ))
    }

    /// Attach a finished download to the cached bubble with `msg_id`.
    fn set_media_path(&mut self, msg_id: i32, path: &Path) -> bool {
        let Some(message) = self.messages.iter_mut().find(|m| m.id == msg_id) else {
            return false;
        };
        message.media_path = Some(path.to_path_buf());
        true
    }

    /// Drop an optimistic bubble the server refused to accept.
    fn remove_message(&mut self, peer: PeerId, random_id: i64) -> Option<usize> {
        if self.selected_peer != Some(peer) {
            return None;
        }
        let row = self
            .messages
            .iter()
            .position(|m| m.id < 0 && m.random_id == random_id)?;
        self.messages.remove(row);
        Some(row)
    }

    /// Apply a successful edit to the cached bubble.
    fn edit_cached(
        &mut self,
        peer: PeerId,
        msg_id: i32,
        text: String,
        rich_text: String,
    ) -> Option<(usize, MessageInfo)> {
        if self.selected_peer != Some(peer) {
            return None;
        }
        let row = self
            .messages
            .iter()
            .position(|message| message.id == msg_id)?;
        let message = &mut self.messages[row];
        message.text = text;
        message.rich_text = rich_text;
        Some((row, message.clone()))
    }

    /// Remove one accepted message from the cached chat.
    fn remove_message_by_id(&mut self, peer: PeerId, msg_id: i32) -> Option<usize> {
        if self.selected_peer != Some(peer) {
            return None;
        }
        let row = self
            .messages
            .iter()
            .position(|message| message.id == msg_id)?;
        self.messages.remove(row);
        Some(row)
    }

    /// Remember the update task so shutdown can abort it.
    fn set_updates_task(&mut self, handle: tokio::task::JoinHandle<()>) {
        self.updates_task = Some(handle);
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
    #[cfg(windows)]
    if std::env::var_os("SLINT_BACKEND").is_none() {
        // FemtoVG uses swash's color glyph rasterizer with the system font fallback.
        if let Err(error) = slint::BackendSelector::new()
            .backend_name("winit-femtovg".into())
            .select()
        {
            tracing::debug!(%error, "could not select the color glyph renderer; using the default backend");
        }
    }
    let (action_tx, action_rx) = mpsc::unbounded_channel();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    let (live_tx, live_rx) = mpsc::channel(LIVE_QUEUE_CAPACITY);
    let (media_tx, media_rx) = mpsc::unbounded_channel();

    let window = AppWindow::new().context("create main window")?;
    ui::attach_callbacks(&window, action_tx.clone());

    let weak = window.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, UI_POLL_INTERVAL, move || {
        for event in (0..LIVE_QUEUE_CAPACITY).map_while(|_| event_rx.try_recv().ok()) {
            ui::apply_event(&weak, event);
        }
    });

    let session_path = resolve_session_path(
        std::env::var("TG_SESSION_PATH").ok().as_deref(),
        &dirs::data_dir().context("no data dir")?,
    );
    let ctx = WorkerContext {
        api_id,
        api_hash: api_hash.to_owned(),
        session_path,
    };
    let state = Arc::new(RwLock::new(AppState::default()));
    let shutdown_state = Arc::clone(&state);
    let worker_state = Arc::clone(&state);
    let mut worker = tokio::spawn(async move {
        let channels = WorkerChannels {
            actions: action_rx,
            live: live_rx,
            media: media_rx,
            live_tx,
            events: event_tx,
            media_tx,
        };
        if let Err(err) = drive_login(ctx, channels, worker_state).await {
            tracing::error!(error = %err, "gui login task failed");
        }
    });

    let outcome = window.run().context("run slint event loop");
    let _ = action_tx.send(UserAction::Shutdown);
    if tokio::time::timeout(Duration::from_secs(2), &mut worker)
        .await
        .is_err()
    {
        worker.abort();
        let _ = worker.await;
    }
    let updates = shutdown_state.write().await.updates_task.take();
    if let Some(handle) = updates {
        handle.abort();
        let _ = handle.await;
    }
    outcome
}

/// Connect, restore an existing session when possible, then consume UI actions.
async fn drive_login(
    ctx: WorkerContext,
    channels: WorkerChannels,
    state: Arc<RwLock<AppState>>,
) -> Result<()> {
    let WorkerChannels {
        mut actions,
        mut live,
        mut media,
        live_tx,
        events,
        media_tx,
    } = channels;
    let draft_path = drafts::path()?;
    let mut drafts = match drafts::Drafts::load(&draft_path).await {
        Ok(drafts) => drafts,
        Err(err) => {
            tracing::warn!(error = %err, "could not load drafts");
            drafts::Drafts::default()
        }
    };
    let mut draft_flush = tokio::time::interval(Duration::from_millis(350));
    draft_flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    match settings::Preferences::load().await {
        Ok(preferences) => {
            let _ = events.send(AppEvent::Preferences(preferences));
        }
        Err(err) => tracing::warn!(error = %err, "could not load preferences"),
    }
    let status = if ctx.session_path.is_file() {
        "Restoring session..."
    } else {
        "Connecting to Telegram..."
    };
    let _ = events.send(AppEvent::Status(status.into()));
    let auth = AuthSession::connect(ctx.api_id, &ctx.api_hash, &ctx.session_path).await?;
    let step = auth.current_step().await;

    // Never drop the session after this point: it owns the network runner and
    // the auth key that every later request reuses. The worker keeps its own
    // Arc so the login steps can still drive the same session.
    let mut auth = Arc::new(auth);
    state.write().await.remember(Arc::clone(&auth));
    let mut older_page = tokio::task::JoinSet::new();
    let mut profile_task = tokio::task::JoinSet::new();
    let mut peer_profile = tokio::task::JoinSet::new();
    let mut profile_target = None;
    let mut profile_presence = None;
    let mut sends = tokio::task::JoinSet::new();
    let mut typing = typing::Typing::default();
    let mut typing_jobs = tokio::task::JoinSet::new();
    let mut search = search::Search::default();
    let mut attachments = attachments::Attachments::default();

    match step {
        Some(AuthStep::LoggedIn) => {
            requests::show_dialogs(&state, &events).await;
            spawn_updates_once(ctx.clone(), &state, live_tx.clone()).await;
        }
        _ => {
            let _ = events.send(AppEvent::Status("Enter your phone number".into()));
        }
    }
    organization::publish_unread(&mut *state.write().await, &events);

    loop {
        tokio::select! {
        biased;
        action = actions.recv() => {
            let Some(action) = action else { break };
            match action {
                UserAction::SubmitPhone(phone) => {
                    let _ = events.send(AppEvent::Status("Requesting code...".into()));
                    report(
                        auth.submit_phone(&phone).await,
                        &events,
                        &state,
                        &ctx,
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
                        &ctx,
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
                        &ctx,
                        &live_tx,
                    )
                    .await;
                }
                UserAction::BackToPhone => {
                    let _ = events.send(AppEvent::Screen(0));
                    let _ = events.send(AppEvent::Status("Enter your phone number".into()));
                }
                UserAction::PickDialog(index) => {
                    search.clear_chat();
                    older_page = tokio::task::JoinSet::new();
                    state.write().await.vim_cursor = index as i32;
                    let _ = events.send(AppEvent::VimCursor(index as i32));
                    let _ = events.send(AppEvent::SearchCleared);
                    let _ = events.send(AppEvent::ChatSearchClear);
                    requests::load_history(index, &state, &events, &media_tx, &drafts).await;
                }
                UserAction::Shutdown => break,
                UserAction::DraftEdited { chat, text } => {
                    if !text.trim().is_empty() && typing_jobs.is_empty() {
                        let guard = state.read().await;
                        let target = guard.selected().and_then(|index| guard.dialog(index))
                            .filter(|dialog| crate::tg::client::chat_key(dialog.peer.id) == chat);
                        if let (Some(dialog), Some(client)) = (target, guard.client()) {
                            if typing.should_send(tokio::time::Instant::now()) {
                                let peer = dialog.peer;
                                typing_jobs.spawn(async move { crate::tg::actions::send_typing(&client, peer).await });
                            }
                        }
                    }
                    drafts.set(chat, text);
                }
                UserAction::SendText {
                    chat,
                    text,
                    reply_to,
                    edit_id,
                } => {
                    let submitted = if let Some(id) = edit_id {
                        let index = {
                            let guard = state.read().await;
                            guard.selected().filter(|index| guard.dialog(*index).is_some_and(|dialog| {
                                crate::tg::client::chat_key(dialog.peer.id) == chat
                            }))
                        };
                        requests::edit_text(index, &text, id, &state, &events).await
                    } else {
                        let mut guard = state.write().await;
                        let request = outbox::Text::New { body: &text, reply_to };
                        match outbox::start(&chat, request, &mut guard, &events, &mut sends) {
                            Ok(()) => true,
                            Err(err) => { status_error(err, &events); false }
                        }
                    };
                    if submitted {
                        if edit_id.is_none() {
                            drafts.clear_if_unchanged(chat.clone(), &text);
                        }
                        let _ = events.send(AppEvent::DraftSubmitted { chat, text, reply_to, edit_id });
                    }
                }
                UserAction::RetrySend { chat, id } => {
                    let mut guard = state.write().await;
                    if let Err(err) = outbox::start(&chat, outbox::Text::Retry(id), &mut guard, &events, &mut sends) {
                        status_error(err, &events);
                    }
                }
                UserAction::DismissSend { chat, id } => {
                    let mut guard = state.write().await;
                    if let Some(peer) = guard.selected_peer.filter(|peer| crate::tg::client::chat_key(*peer) == chat) {
                        if let Some(nonce) = guard.outbox.dismiss(peer, id) {
                            if let (Some(row), Some(index)) = (guard.remove_message(peer, nonce), guard.selected()) {
                                let _ = events.send(AppEvent::DeleteMessage { index, row });
                            }
                        }
                    }
                }
                UserAction::PickAttachment { chat, caption } => {
                    attachments.start(&*state.read().await, &chat, caption, &events);
                }
                UserAction::CancelAttachment => attachments.cancel(),
                UserAction::MessageMenu { chat, id, command } => {
                    use ui::MessageCommand;
                    if !conversations::open_chat_matches(&*state.read().await, &chat) {
                        continue;
                    }
                    match command {
                        MessageCommand::Copy => requests::copy_message(id, &state, &events).await,
                        MessageCommand::Reply => requests::reply_message(id, &state, &events),
                        MessageCommand::Edit => requests::begin_edit(id, &state, &events),
                        MessageCommand::Delete => {
                            if conversations::deletable(&*state.read().await, &chat, id) {
                                requests::delete_message(id, &state, &events).await;
                            }
                        }
                        MessageCommand::Forward => {
                            let targets = conversations::forward_targets(&*state.read().await, &chat, id);
                            if !targets.is_empty() {
                                let _ = events.send(AppEvent::ForwardTargets { chat, id, targets });
                            }
                        }
                    }
                }
                UserAction::ForwardMessage { chat, id, destination } => {
                    conversations::forward(&chat, id, &destination, &state, &events).await;
                }
                UserAction::DialogMenu { chat, command } => {
                    conversations::change(&chat, command, &state, &events).await;
                }
                UserAction::EditLatest(chat) => {
                    let target = {
                        let guard = state.read().await;
                        guard.selected_peer.filter(|peer| crate::tg::client::chat_key(*peer) == chat)
                            .and_then(|_| requests::latest_editable(guard.messages()))
                    };
                    if let Some(id) = target {
                        requests::begin_edit(id, &state, &events);
                    }
                }
                UserAction::CancelComposerMode => {
                    let _ = events.send(AppEvent::ComposerModeClear);
                }
                UserAction::MarkRead(chat) => {
                    if !state.read().await.historical {
                        requests::mark_read(chat, &state, &events).await;
                    }
                }
                UserAction::OpenSettings => {
                    let _ = events.send(AppEvent::Screen(4));
                    if profile_task.is_empty() {
                        if let Some(client) = state.read().await.client() {
                            profile_task.spawn(requests::load_profile(client, events.clone()));
                        }
                    }
                    settings::show_cache_size(&events).await;
                }
                UserAction::CloseSettings => {
                    let _ = events.send(AppEvent::Screen(3));
                }
                UserAction::LogOut => {
                    attachments = attachments::Attachments::default();
                    state.write().await.cancel_full_photo();
                    let _ = events.send(AppEvent::AttachmentProgress { label: String::new(), cancel: false });
                    search.clear_chat();
                    search.clear_global();
                    typing_jobs.shutdown().await;
                    typing = typing::Typing::default();
                    let _ = events.send(AppEvent::Typing(String::new()));
                    sends.shutdown().await;
                    profile_task.shutdown().await;
                    peer_profile.shutdown().await;
                    profile_target = None;
                    profile_presence = None;
                    older_page.shutdown().await;
                    let mut guard = state.write().await;
                    let updates = guard.updates_task.take();
                    let mut downloads = std::mem::take(&mut guard.media_tasks);
                    drop(guard);
                    downloads.shutdown().await;
                    if let Some(handle) = updates {
                        handle.abort();
                        let _ = handle.await;
                    }
                    while live.try_recv().is_ok() {}
                    while media.try_recv().is_ok() {}
                    let session = state.read().await.session();
                    let active = session.as_deref().unwrap_or(&auth);
                    let account = tg_rs::transport::RealTg::account(active.client());
                    if let Err(err) = logout::invalidate(&account).await {
                        tracing::debug!(error = %err, "sign out request failed");
                    }
                    drop(account);
                    *state.write().await = AppState::default();
                    state.write().await.unread_dirty = true;
                    drafts.clear();
                    if let Err(err) = drafts.save(&draft_path).await {
                        status_error(err, &events);
                    }
                    let same_session = session.as_ref().is_some_and(|s| Arc::ptr_eq(s, &auth));
                    if same_session { drop(auth); } else { close_session(auth).await; }
                    if let Some(session) = session { close_session(session).await; }
                    let _ = events.send(AppEvent::ProfileCleared);
                    let _ = events.send(AppEvent::Screen(0));
                    let _ = events.send(AppEvent::Dialogs(Vec::new()));
                    let _ = events.send(AppEvent::DialogsPageFinished(false));
                    let _ = events.send(AppEvent::Folders(Vec::new()));
                    let _ = events.send(AppEvent::Selected(-1));
                    let _ = events.send(AppEvent::ClearDraft);
                    let _ = events.send(AppEvent::ComposerModeClear);
                    let _ = events.send(AppEvent::SearchCleared);
                    let _ = events.send(AppEvent::ChatSearchClear);
                    let _ = events.send(AppEvent::LightboxClose);
                    if let Err(err) = logout::remove_local(&ctx.session_path).await {
                        status_error(err, &events);
                        return Ok(());
                    }
                    match AuthSession::connect(ctx.api_id, &ctx.api_hash, &ctx.session_path).await {
                        Ok(fresh) => {
                            auth = Arc::new(fresh);
                            state.write().await.remember(Arc::clone(&auth));
                            let _ = events.send(AppEvent::Status("Signed out".into()));
                        }
                        Err(err) => {
                            status_error(err, &events);
                            return Ok(());
                        }
                    }
                }
                UserAction::ClearCache => {
                    let mut guard = state.write().await;
                    guard.cancel_full_photo();
                    let mut downloads = std::mem::take(&mut guard.media_tasks);
                    drop(guard);
                    downloads.shutdown().await;
                    while media.try_recv().is_ok() {}
                    let _ = events.send(AppEvent::LightboxClose);
                    requests::clear_cache(&events).await;
                    settings::show_cache_size(&events).await;
                }
                UserAction::CopyProfileId(id) => requests::copy_text(id, &events).await,
                UserAction::OpenPeerProfile(chat) => {
                    let guard = state.read().await;
                    let selected = guard.selected().and_then(|index| guard.dialog(index));
                    let target = selected.filter(|dialog| crate::tg::client::chat_key(dialog.peer.id) == chat)
                        .map(|dialog| dialog.peer).zip(guard.client());
                    drop(guard);
                    if let Some((peer, client)) = target {
                        peer_profile.shutdown().await;
                        profile_target = Some(peer.id);
                        profile_presence = None;
                        peer_profile.spawn(async move { crate::tg::profile::get(&client, peer).await });
                    }
                }
                UserAction::ClosePeerProfile => {
                    profile_target = None;
                    profile_presence = None;
                    peer_profile.shutdown().await;
                }
                UserAction::SavePreferences(preferences) => {
                    if let Err(err) = preferences.save().await {
                        status_error(err, &events);
                    }
                }
                UserAction::SearchGlobal(query) => {
                    search.clear_global();
                    let query = query.trim().to_owned();
                    let mut guard = state.write().await;
                    guard.set_search_results(query.clone(), Vec::new());
                    let _ = events.send(AppEvent::SearchPending(query.chars().count() >= 2));
                    if query.chars().count() >= 2 {
                        if let Some(client) = guard.client() {
                            search.start_global(client, query);
                        }
                    }
                }
                UserAction::PickSearchResult(index) => {
                    search.clear_chat();
                    search.clear_global();
                    older_page = tokio::task::JoinSet::new();
                    requests::pick_search_result(index, &state, &events, &media_tx, &drafts).await;
                }
                UserAction::LocalSearch(query) => {
                    search.clear_chat();
                    let query = query.trim().to_owned();
                    let _ = events.send(AppEvent::ChatSearchPending(!query.is_empty()));
                    let guard = state.read().await;
                    if !query.is_empty() {
                        if let Some((client, dialog)) = guard.client().zip(guard.selected().and_then(|index| guard.dialog(index))) {
                            search.start_chat(dialog.peer, client, guard.local_index.clone(), query);
                        }
                    }
                }
                UserAction::ClearLocalSearch => {
                    search.clear_chat();
                    let _ = events.send(AppEvent::ChatSearchClear);
                }
                UserAction::MoreGlobalSearch => search.more_global(),
                UserAction::MoreChatSearch => search.more_chat(state.read().await.selected_peer),
                UserAction::JumpSearch { chat, id } => {
                    let selected = {
                        let guard = state.read().await;
                        guard.selected().filter(|&index| guard.dialog(index).is_some_and(|dialog| crate::tg::client::chat_key(dialog.peer.id) == chat))
                    };
                    if let Some(index) = selected {
                        search.clear_chat();
                        older_page = tokio::task::JoinSet::new();
                        requests::load_history_at(index, id, &state, &events, &media_tx, &drafts).await;
                    }
                }
                UserAction::LoadMoreDialogs => {
                    requests::load_more_dialogs(&state, &events).await;
                }
                UserAction::LoadOlder(chat) => {
                    history::request(chat, &state, &events, &mut older_page).await;
                }
                UserAction::VimKey(key) => match key.as_str() {
                    "j" | "k" => {
                        let (cursor, len) = {
                            let guard = state.read().await;
                            (guard.vim_cursor, guard.visible_dialogs().count())
                        };
                        let delta = if key == "j" { 1 } else { -1 };
                        let next = vim_move(cursor, delta, len);
                        state.write().await.vim_cursor = next;
                        let _ = events.send(AppEvent::VimCursor(next));
                    }
                    "enter" => {
                        search.clear_chat();
                        older_page = tokio::task::JoinSet::new();
                        let index = state.read().await.vim_cursor;
                        requests::load_history(index as usize, &state, &events, &media_tx, &drafts).await;
                    }
                    "i" => {
                        let _ = events.send(AppEvent::FocusComposer);
                    }
                    "escape" => {
                        search.clear_chat();
                        search.clear_global();
                        state.write().await.set_search_results(String::new(), Vec::new());
                        let _ = events.send(AppEvent::ChatSearchClear);
                        let _ = events.send(AppEvent::SearchCleared);
                        let _ = events.send(AppEvent::ComposerModeClear);
                        let _ = events.send(AppEvent::LightboxClose);
                        let _ = events.send(AppEvent::UnfocusComposer);
                    }
                    _ => {}
                },
                UserAction::PickFolder(id) => {
                    requests::select_folder(id, &state, &events).await;
                    if state.read().await.selected_peer.is_none() {
                        search.clear_chat();
                        let _ = events.send(AppEvent::ChatSearchClear);
                        older_page = tokio::task::JoinSet::new();
                    }
                }
                UserAction::OpenLightbox(msg_id) => {
                    open_lightbox(msg_id, &mut *state.write().await, &media_tx);
                }
                UserAction::CloseLightbox => {
                    let _ = events.send(AppEvent::LightboxClose);
                }
            }
        }
        Some(result) = sends.join_next() => {
            match result {
                Ok(result) => outbox::finish(result, &state, &events).await,
                Err(err) => tracing::error!(error = %err, "text send job failed"),
            }
        }
        Some(result) = attachments.jobs.join_next() => {
            let _ = events.send(AppEvent::AttachmentProgress { label: String::new(), cancel: false });
            match result {
                Ok(result) => match result.message {
                    Ok(Some(message)) => {
                        let snapshot = crate::tg::client::message_info(&message, 0);
                        let download = snapshot.media.is_some().then(|| Box::new(message));
                        requests::handle_live_message(result.peer, snapshot, download, &state, &events, &media_tx).await;
                        let _ = events.send(AppEvent::Status("Attachment sent".into()));
                    }
                    Ok(None) => { let _ = events.send(AppEvent::Status("Attachment cancelled".into())); }
                    Err(err) => status_error(err, &events),
                },
                Err(err) => status_error(err, &events),
            }
        }
        Some(result) = search.global.join_next() => {
            match result {
                Ok(Ok(page)) => {
                    let (items, more) = search.finish_global(page);
                    let mut guard = state.write().await;
                    let more = search::append_global(&mut guard.search_results, items, more);
                    let _ = events.send(AppEvent::SearchResults(guard.search_results.clone(), more));
                }
                error => {
                    let hits = state.read().await.search_results.clone();
                    let _ = events.send(AppEvent::SearchResults(hits, false));
                    match error {
                        Ok(Err(err)) => status_error(err, &events),
                        Err(err) => status_error(err, &events),
                        Ok(Ok(_)) => {}
                    }
                }
            }
        }
        Some(result) = search.chat.join_next() => {
            match result {
                Ok(Ok((peer, page))) if state.read().await.selected_peer == Some(peer) => {
                    let (items, more) = search.finish_chat(peer, page);
                    let _ = events.send(AppEvent::ChatSearch(items, more));
                }
                Ok(Ok(_)) => {}
                Ok(Err(err)) => {
                    let _ = events.send(AppEvent::ChatSearch(search.chat_results().to_vec(), false));
                    status_error(err, &events);
                }
                Err(err) => {
                    let _ = events.send(AppEvent::ChatSearch(search.chat_results().to_vec(), false));
                    status_error(err, &events);
                }
            }
        }
        _ = draft_flush.tick() => {
            if let Err(err) = drafts.save(&draft_path).await {
                tracing::warn!(error = %err, "could not save drafts");
            }
            if typing.expire(tokio::time::Instant::now()) {
                let _ = events.send(AppEvent::Typing(String::new()));
            }
            if let Some(presence @ crate::tg::profile::Presence::OnlineUntil(_)) = profile_presence {
                if presence.label(chrono::Utc::now().timestamp()) == "Offline" {
                    profile_presence = Some(crate::tg::profile::Presence::Offline);
                    let _ = events.send(AppEvent::PeerPresence("Offline".into()));
                }
            }
        }
        Some(_) = typing_jobs.join_next() => {}
        Some(page) = older_page.join_next() => {
            match page {
                Ok(page) => history::finish(page, &state, &events, &media_tx).await,
                Err(error) if error.is_cancelled() => {}
                Err(error) => {
                    let _ = events.send(AppEvent::OlderPageFinished);
                    status_error(error, &events);
                }
            }
        }
        Some(result) = profile_task.join_next() => {
            if let Err(err) = result {
                status_error(err, &events);
            }
        }
        Some(result) = peer_profile.join_next() => {
            match result {
                Ok(Ok(profile)) => {
                    let presence = profile_presence.get_or_insert(profile.presence);
                    let _ = events.send(AppEvent::PeerProfile(profile));
                    let _ = events.send(AppEvent::PeerPresence(presence.label(chrono::Utc::now().timestamp()).into()));
                }
                Ok(Err(error)) => {
                    if let Some(peer) = profile_target {
                        let _ = events.send(AppEvent::PeerProfile(crate::tg::profile::PeerProfile {
                            id: crate::tg::client::chat_key(peer), name: "Profile unavailable".into(),
                            username: String::new(), photo: None, presence: crate::tg::profile::Presence::Unknown,
                        }));
                    }
                    status_error(error, &events);
                }
                Err(error) if !error.is_cancelled() => status_error(error, &events),
                Err(_) => {}
            }
        }

        Some(update) = live.recv() => {
            match update {
                LiveEvent::NewMessage {
                    peer,
                    message,
                    download,
                } => {
                    if !message.is_outgoing && typing.cancel(peer) {
                        let _ = events.send(AppEvent::Typing(String::new()));
                    }
                    requests::handle_live_message(
                        peer, message, download, &state, &events, &media_tx,
                    )
                    .await;
                }
                LiveEvent::MessageEdited { peer, message } => {
                    requests::apply_live_edit(peer, message, &state, &events).await;
                    search.refresh_chat(&state, &events).await;
                }
                LiveEvent::MessagesDeleted { scope, ids } => {
                    requests::apply_live_deletion(scope, ids, &state, &events).await;
                    search.refresh_chat(&state, &events).await;
                }
                LiveEvent::MessageId { nonce, id } => {
                    if id > 0 {
                        outbox::finish((nonce, Ok(tg_rs::text_send::Acknowledgement { id, date: None })), &state, &events).await;
                    }
                }
                LiveEvent::Typing { peer, active } => {
                    if active && state.read().await.selected_peer == Some(peer) {
                        typing.observe(peer, tokio::time::Instant::now());
                        let _ = events.send(AppEvent::Typing(crate::tg::client::chat_key(peer)));
                    } else if !active && typing.cancel(peer) {
                        let _ = events.send(AppEvent::Typing(String::new()));
                    }
                }
                LiveEvent::Presence { peer, status } => {
                    if profile_target == Some(peer) {
                        profile_presence = Some(status);
                        let _ = events.send(AppEvent::PeerPresence(status.label(chrono::Utc::now().timestamp()).into()));
                    }
                }
                LiveEvent::StreamFailed(err) => {
                    status_error(format!("updates: {err}"), &events);
                }
            }
        }

        // Finished downloads are applied to the cache first, so switching
        // folders and back still shows the image instead of "Loading...".
        Some(MediaResult { peer, msg_id, path, pixels, full }) = media.recv() => {
            let mut guard = state.write().await;
            if guard.selected_peer == Some(peer) {
                if full {
                    if let Some(pixels) = pixels {
                        let _ = events.send(AppEvent::FullMediaReady { msg_id, pixels });
                    }
                } else if let Some(index) = guard.selected() {
                    if pixels.is_some() { guard.set_media_path(msg_id, &path); }
                    if guard.messages().iter().any(|message| message.id == msg_id) {
                        let _ = events.send(AppEvent::MediaReady { index, msg_id, pixels });
                    }
                }
            }
        }

        }
        organization::publish_unread(&mut *state.write().await, &events);
    }
    state.write().await.cancel_full_photo();
    drafts.save(&draft_path).await?;
    Ok(())
}

async fn close_session(session: Arc<AuthSession>) {
    if let Ok(session) = Arc::try_unwrap(session) {
        session.shutdown().await;
    }
}

/// Push the next screen for a successful step, or a non-fatal error status.
/// Codes and passwords are never included in the status text.
async fn report(
    result: Result<AuthStep>,
    events: &mpsc::UnboundedSender<AppEvent>,
    state: &Arc<RwLock<AppState>>,
    ctx: &WorkerContext,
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
                spawn_updates_once(ctx.clone(), state, live.clone()).await;
            }
        },
        Err(err) => status_error(err, events),
    }
}

/// Start the live update task once, after dialogs have cached the peers.
async fn spawn_updates_once(
    ctx: WorkerContext,
    state: &Arc<RwLock<AppState>>,
    live: mpsc::Sender<LiveEvent>,
) {
    if !state.write().await.mark_updates_started() {
        return;
    }
    let task_state = Arc::clone(state);
    let handle = tokio::spawn(async move {
        updates_loop(ctx, task_state, live).await;
    });
    state.write().await.set_updates_task(handle);
}

/// Run the stream, then reconnect with a fixed backoff whenever it fails.
async fn updates_loop(
    ctx: WorkerContext,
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
                session
                    .take_updates()
                    .await
                    .map(|receiver| (client, receiver))
            }
            None => None,
        };

        match pair {
            Some((client, receiver)) => {
                if let Err(err) = updates::stream_once(client, receiver, &live).await {
                    if live
                        .send(LiveEvent::StreamFailed(err.to_string()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                    tokio::time::sleep(RECONNECT_DELAY).await;
                    reconnect_session(&ctx, &state).await;
                }
            }
            None => {
                reconnect_session(&ctx, &state).await;
                tokio::time::sleep(RECONNECT_DELAY).await;
            }
        }
    }
}

/// Rebuild the sender pool so the update stream gets a fresh receiver.
async fn reconnect_session(ctx: &WorkerContext, state: &Arc<RwLock<AppState>>) {
    match AuthSession::connect(ctx.api_id, &ctx.api_hash, &ctx.session_path).await {
        Ok(auth) => state.write().await.remember(Arc::new(auth)),
        Err(err) => tracing::warn!(error = %err, "update stream reconnect failed"),
    }
}

/// Best cached image for a message: the full copy, then the feed preview.
fn lightbox_path(message: &MessageInfo, cache_dir: &Path) -> (Option<PathBuf>, bool) {
    let full = message
        .media
        .as_ref()
        .and_then(|reference| downloader::cached_full_path(cache_dir, reference.file_id));
    let complete = full.is_some();
    (full.or_else(|| message.media_path.clone()), complete)
}

/// Show the best cached image for `msg_id` in the lightbox overlay.
fn open_lightbox(msg_id: i32, state: &mut AppState, media: &mpsc::UnboundedSender<MediaResult>) {
    let target = state
        .selected()
        .and_then(|index| state.dialog(index))
        .map(|dialog| dialog.peer);
    let Some((peer, message)) =
        target.zip(state.messages().iter().find(|message| message.id == msg_id))
    else {
        return;
    };
    if !message
        .media
        .as_ref()
        .is_some_and(|reference| reference.kind == crate::tg::MediaKind::Photo)
    {
        return;
    }
    let Some(dir) = downloader::media_cache_dir() else {
        return;
    };
    let (path, complete) = lightbox_path(message, &dir);
    if state
        .full_photo
        .as_ref()
        .is_some_and(|(current, id, task)| {
            *current == peer.id && *id == msg_id && !task.is_finished()
        })
    {
        return;
    }
    let Some(client) = state.client() else { return };
    state.cancel_full_photo();
    let media = media.clone();
    state.full_photo = Some((
        peer.id,
        msg_id,
        tokio::spawn(async move {
            let result = async {
                if let Some(path) = path.filter(|_| complete) {
                    return Ok(path);
                }
                let message = client
                    .get_messages_by_id(peer, &[msg_id])
                    .await?
                    .into_iter()
                    .flatten()
                    .next()
                    .context("photo is no longer available")?;
                downloader::download_full_photo(&client, &message, &dir).await
            }
            .await;
            match result {
                Ok(path) => {
                    let pixels =
                        crate::tg::pixels::load(path.clone(), crate::tg::pixels::LIGHTBOX_EDGE)
                            .await
                            .ok();
                    let _ = media.send(MediaResult {
                        peer: peer.id,
                        msg_id,
                        path,
                        pixels,
                        full: true,
                    });
                }
                Err(err) => tracing::debug!(%err, "could not download full photo"),
            }
        }),
    ));
}

/// Show a failure in the status bar without panicking or leaving the app.
fn status_error(err: impl std::fmt::Display, events: &mpsc::UnboundedSender<AppEvent>) {
    let message = err.to_string().replace(['\r', '\n'], " ");
    let _ = events.send(AppEvent::Status(format!("Error: {message}")));
}

#[cfg(test)]
mod tests {
    use std::time::Duration;
    use tokio::sync::mpsc;

    use grammers_client::session::types::{PeerAuth, PeerRef};

    use super::{
        status_error, vim_move, AppState, DialogInfo, FolderInfo, MessageChange, MessageInfo,
        PeerId, SearchHit, ARCHIVE_FOLDER_ID, CACHED_CHAT_TAIL, UI_POLL_INTERVAL,
    };
    use crate::tg::downloader::{self, MediaRef};
    use crate::tg::MediaKind;
    use crate::ui::AppEvent;

    pub(super) fn dialog(id: i64, title: &str) -> DialogInfo {
        DialogInfo {
            title: title.into(),
            unread_count: 0,
            preview: String::new(),
            date: String::new(),
            peer: PeerRef {
                id: PeerId::user(id).unwrap(),
                auth: PeerAuth::default(),
            },
            read_outbox_max_id: 0,
            photo: None,
            is_pinned: false,
            is_archived: false,
            kind: Default::default(),
            muted: false,
            unread_mark: false,
        }
    }

    fn message_at(
        text: &str,
        outgoing: bool,
        id: i32,
        random_id: i64,
        sent_at_ms: i64,
    ) -> MessageInfo {
        MessageInfo {
            text: text.into(),
            rich_text: text.into(),
            is_outgoing: outgoing,
            sender: None,
            date: 0,
            date_label: String::new(),
            is_read: false,
            id,
            random_id,
            reply_to: None,
            failed: false,
            sent_at_ms,
            media: None,
            media_path: None,
        }
    }

    fn message(text: &str, outgoing: bool) -> MessageInfo {
        message_at(text, outgoing, 0, 0, 0)
    }

    fn chat_dialog(id: i64, title: &str) -> DialogInfo {
        let mut row = dialog(id, title);
        row.peer.id = PeerId::chat(id).expect("valid chat id");
        row.kind = crate::tg::client::DialogKind::Group;
        row
    }

    fn folder(id: i32, title: &str, include: Vec<PeerId>, exclude: Vec<PeerId>) -> FolderInfo {
        FolderInfo {
            id,
            title: title.into(),
            include_peers: include,
            exclude_peers: exclude,
            groups: false,
            broadcasts: false,
            exclude_archived: true,
            ..FolderInfo::default()
        }
    }

    #[test]
    fn state_starts_without_session() {
        let state = AppState::default();
        assert!(state.session.is_none());
        assert!(state.dialogs.is_empty());
        assert_eq!(state.selected(), None);
        assert!(!state.updates_started);
        assert!(state.updates_task.is_none());
        assert!(state.session().is_none());
    }

    #[test]
    fn vim_cursor_clamps_to_the_visible_list() {
        assert_eq!(vim_move(0, 1, 3), 1);
        assert_eq!(vim_move(2, 1, 3), 2);
        assert_eq!(vim_move(0, -1, 3), 0);
        assert_eq!(vim_move(5, -1, 3), 2);
        assert_eq!(vim_move(1, -1, 3), 0);
        assert_eq!(vim_move(0, 1, 0), 0);
    }

    #[test]
    fn switching_chats_keeps_only_the_recent_tail() {
        let mut state = AppState::default();
        let messages = (0..120)
            .map(|id| message_at(&format!("m{id}"), false, id, 0, 0))
            .collect::<Vec<_>>();
        state.set_open(0, PeerId::user(1).expect("valid peer"), messages);
        state.close_chat();
        assert_eq!(state.messages().len(), CACHED_CHAT_TAIL);
        assert_eq!(state.messages().first().expect("tail").text, "m70");
    }

    #[test]
    fn ui_poll_interval_is_one_frame() {
        assert!(UI_POLL_INTERVAL <= Duration::from_millis(20));
    }

    #[test]
    fn update_task_starts_only_once() {
        let mut state = AppState::default();
        assert!(state.mark_updates_started());
        assert!(!state.mark_updates_started());
    }

    #[test]
    fn live_incoming_message_updates_the_local_cache() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice"), dialog(2, "Bob")]);

        let (delta, _) = state
            .apply_message(PeerId::user(2).unwrap(), &message("from phone", false))
            .expect("cached dialog");
        assert_eq!(delta.from, Some(1));
        assert_eq!(delta.to, Some(0));
        assert!(!delta.open_chat);
        assert!(!delta.selected_changed);
        assert_eq!(delta.unread, 1);
        assert_eq!(delta.preview, "from phone");
        assert_eq!(state.dialogs[0].title, "Bob");
        assert_eq!(state.dialogs[0].unread_count, 1);
        assert_eq!(state.dialogs[0].preview, "from phone");
    }

    #[test]
    fn live_message_stays_below_pinned_chats() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Pinned"), dialog(2, "Bob")]);
        state.dialogs[0].is_pinned = true;

        let _ = state
            .apply_message(PeerId::user(2).unwrap(), &message("hi", false))
            .expect("cached dialog");

        assert_eq!(state.dialogs[0].title, "Pinned");
        assert_eq!(state.dialogs[1].title, "Bob");
    }

    #[test]
    fn live_message_in_open_chat_stays_unread_until_the_feed_reports_bottom() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice"), dialog(2, "Bob")]);
        let peer = PeerId::user(2).unwrap();
        state.set_open(1, peer, vec![message("old", false)]);

        let (delta, _) = state
            .apply_message(peer, &message("new", false))
            .expect("cached dialog");
        assert!(delta.open_chat);
        assert_eq!(delta.unread, 1);
        assert_eq!(delta.selected, Some(0));
        assert!(delta.selected_changed);
        assert_eq!(state.messages.len(), 2);
        assert_eq!(state.messages[1].text, "new");
        assert_eq!(state.dialogs[0].title, "Bob");
    }

    #[test]
    fn live_outgoing_message_keeps_unread_unchanged() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        let (delta, _) = state
            .apply_message(PeerId::user(1).unwrap(), &message("sent", true))
            .expect("cached dialog");
        assert_eq!(delta.unread, 0);
        assert_eq!(delta.preview, "sent");
    }

    #[test]
    fn unknown_peer_does_not_touch_the_cache() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        assert!(state
            .apply_message(PeerId::user(9).unwrap(), &message("hi", false))
            .is_none());
        assert_eq!(state.dialogs.len(), 1);
        assert_eq!(state.dialogs[0].title, "Alice");
    }

    #[test]
    fn real_folder_shows_only_its_included_peers() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice"), dialog(2, "Bob")]);
        state.set_folders(vec![folder(
            2,
            "Work",
            vec![PeerId::user(2).expect("valid peer")],
            Vec::new(),
        )]);

        assert_eq!(state.visible_dialogs().count(), 2);
        state.set_folder_id(2);
        assert_eq!(state.visible_dialogs().count(), 1);
        assert_eq!(state.dialog(0).map(|d| d.title.as_str()), Some("Bob"));
    }

    #[test]
    fn self_peer_in_a_folder_matches_the_saved_messages_dialog() {
        let real_user = PeerId::user(7).expect("valid user");

        let mut state = AppState::default();
        let mut saved = dialog(7, "Saved Messages");
        saved.kind = crate::tg::client::DialogKind::Saved;
        state.set_dialogs(vec![dialog(1, "Alice"), saved]);
        state.set_folders(vec![folder(
            2,
            "Self",
            vec![PeerId::self_user()],
            Vec::new(),
        )]);
        state.set_folder_id(2);
        let visible: Vec<_> = state.visible_dialogs().collect();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].title, "Saved Messages");
        assert_eq!(visible[0].peer.id, real_user);
    }

    #[test]
    fn appended_dialog_pages_are_deduplicated_and_folder_filtered() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        let second = dialog(2, "Bob");
        let duplicate = dialog(1, "Alice again");
        let third = dialog(3, "Carol");
        let added = state.merge_dialogs(vec![second, duplicate, third]);
        assert_eq!(added.len(), 2);
        assert_eq!(state.dialogs.len(), 3);
        assert_eq!(state.dialogs[1].title, "Bob");
    }

    #[test]
    fn excluded_peers_are_removed_from_a_kind_filter() {
        let mut state = AppState::default();
        state.set_dialogs(vec![
            dialog(1, "Alice"),
            chat_dialog(3, "Team"),
            chat_dialog(4, "Other"),
        ]);
        let mut work = folder(
            2,
            "Work",
            Vec::new(),
            vec![PeerId::chat(4).expect("valid chat")],
        );
        work.groups = true;
        state.set_folders(vec![work]);
        state.set_folder_id(2);

        let visible = state.visible_dialogs();
        let titles: Vec<_> = visible.map(|d| d.title.as_str()).collect();
        assert_eq!(titles, ["Team"]);
    }

    #[test]
    fn archive_is_a_separate_folder() {
        let mut state = AppState::default();
        let mut archived = dialog(2, "Archived");
        archived.is_archived = true;
        state.set_dialogs(vec![dialog(1, "Alice"), archived]);

        assert_eq!(state.dialog(0).map(|row| row.title.as_str()), Some("Alice"));
        state.set_folder_id(ARCHIVE_FOLDER_ID);
        assert_eq!(
            state.dialog(0).map(|row| row.title.as_str()),
            Some("Archived")
        );
        assert_eq!(state.folder_title(), "Archived chats");
    }

    #[test]
    fn user_folder_title_is_used_in_the_status_bar() {
        let mut state = AppState::default();
        state.set_folders(vec![folder(7, "Reading list", Vec::new(), Vec::new())]);
        state.set_folder_id(7);
        assert_eq!(state.folder_title(), "Reading list");
    }

    #[test]
    fn status_errors_stay_on_one_line() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        status_error("flood wait\ntry later", &tx);
        match rx.try_recv().expect("status event") {
            AppEvent::Status(text) => assert_eq!(text, "Error: flood wait try later"),
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn same_server_id_updates_instead_of_appending() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        let peer = PeerId::user(1).expect("valid peer");
        let cached = message_at("sent", true, 42, 0, 1_000);
        state.set_open(0, peer, vec![cached.clone()]);

        let (_, change) = state.apply_message(peer, &cached).expect("cached dialog");
        assert_eq!(change, MessageChange::None);
        assert_eq!(state.messages().len(), 1);
    }

    #[test]
    fn matching_random_id_replaces_the_optimistic_bubble() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        let peer = PeerId::user(1).expect("valid peer");
        state.set_open(0, peer, vec![message_at("hi", true, -7, 99, 1_000)]);
        let accepted = message_at("hi", true, 42, 99, 1_000);

        let (_, change) = state.apply_message(peer, &accepted).expect("cached dialog");
        assert_eq!(
            change,
            MessageChange::Replace {
                row: 0,
                message: accepted.clone()
            }
        );
        assert_eq!(state.messages().len(), 1);
        assert_eq!(state.messages()[0].id, 42);
        assert_eq!(state.messages()[0].random_id, 99);
    }

    #[test]
    fn identical_text_from_another_device_does_not_acknowledge_a_pending_send() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        let peer = PeerId::user(1).expect("valid peer");
        let now = chrono::Utc::now().timestamp_millis();
        state.set_open(0, peer, vec![message_at("hey", true, -5, 99, now)]);
        let accepted = message_at("hey", true, 77, 0, now);

        let (_, change) = state.apply_message(peer, &accepted).expect("cached dialog");
        assert!(matches!(change, MessageChange::Append(_)));
        assert_eq!(state.messages()[0].random_id, 99);
        assert_eq!(state.messages().len(), 2);
    }

    #[test]
    fn old_or_incoming_messages_are_not_mistaken_for_echoes() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        let peer = PeerId::user(1).expect("valid peer");
        let now = chrono::Utc::now().timestamp_millis();
        state.set_open(
            0,
            peer,
            vec![
                message_at("old", true, -5, 0, now - 6_000),
                message_at("in", false, -6, 0, now),
            ],
        );

        let (_, old) = state
            .apply_message(peer, &message_at("old", true, 1, 0, now))
            .expect("cached dialog");
        let (_, incoming) = state
            .apply_message(peer, &message_at("in", false, 2, 0, now))
            .expect("cached dialog");
        assert!(matches!(old, MessageChange::Append(_)));
        assert!(matches!(incoming, MessageChange::Append(_)));
        assert_eq!(state.messages().len(), 4);
    }

    #[test]
    fn opening_a_new_chat_replaces_the_cached_feed() {
        let mut state = AppState::default();
        let first = PeerId::user(1).expect("valid peer");
        let second = PeerId::user(2).expect("valid peer");
        state.set_dialogs(vec![dialog(1, "Alice"), dialog(2, "Bob")]);
        state.set_open(0, first, vec![message("old history", false)]);
        state.set_open(1, second, vec![message("fresh history", false)]);

        assert_eq!(state.messages().len(), 1);
        assert_eq!(state.messages()[0].text, "fresh history");
    }

    #[test]
    fn media_ready_updates_the_cached_bubble() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice")]);
        let peer = PeerId::user(1).expect("valid peer");
        let mut with_media = message_at("photo", false, 5, 0, 0);
        with_media.media = Some(MediaRef {
            file_id: 42,
            kind: MediaKind::Photo,
        });
        state.set_open(0, peer, vec![with_media]);

        let path = std::path::PathBuf::from("cache/42.jpg");
        assert!(state.set_media_path(5, &path));
        assert_eq!(
            state.messages()[0].media_path.as_deref(),
            Some(path.as_path())
        );
        assert!(!state.set_media_path(9, &path));
    }

    #[test]
    fn search_results_are_kept_for_clicks() {
        let mut state = AppState::default();
        let hit = SearchHit {
            title: "Alice".into(),
            preview: "hello".into(),
            peer: grammers_client::session::types::PeerRef {
                id: PeerId::user(42).expect("valid user"),
                auth: grammers_client::session::types::PeerAuth::default(),
            },
            message_id: Some(1),
            kind: Default::default(),
        };
        state.set_search_results("he".into(), vec![hit]);
        assert_eq!(state.search_query, "he");
        assert_eq!(
            state.search_result(0).map(|hit| hit.title.as_str()),
            Some("Alice")
        );
        assert!(state.search_result(1).is_none());

        state.remember_dialog(DialogInfo {
            title: "Alice".into(),
            unread_count: 0,
            preview: "hello".into(),
            date: String::new(),
            peer: state.search_result(0).expect("hit").peer,
            read_outbox_max_id: 0,
            photo: None,
            is_pinned: false,
            is_archived: false,
            kind: Default::default(),
            muted: false,
            unread_mark: false,
        });
        state.remember_dialog(DialogInfo {
            title: "Alice".into(),
            unread_count: 0,
            preview: "hello".into(),
            date: String::new(),
            peer: state.search_result(0).expect("hit").peer,
            read_outbox_max_id: 0,
            photo: None,
            is_pinned: false,
            is_archived: false,
            kind: Default::default(),
            muted: false,
            unread_mark: false,
        });
        assert_eq!(state.dialogs.len(), 1);
    }

    #[test]
    fn older_pages_prepend_without_duplicating_live_messages() {
        let mut state = AppState::default();
        let peer = PeerId::user(1).expect("valid peer");
        state.set_open(
            0,
            peer,
            vec![
                message_at("oldest loaded", false, 20, 0, 0),
                message_at("newest loaded", false, 30, 0, 0),
                message_at("live", false, 31, 0, 0),
            ],
        );
        assert_eq!(state.oldest_message_id(), Some(20));
        let added = state.prepend_history(vec![
            message_at("page two", false, 10, 0, 0),
            message_at("duplicate", false, 10, 0, 0),
            message_at("live", false, 31, 0, 0),
            message_at("page one", false, 15, 0, 0),
        ]);
        assert_eq!(added.len(), 2);
        assert_eq!(state.messages().len(), 5);
        assert_eq!(state.messages()[0].text, "page two");
        let ids: Vec<_> = state.messages().iter().map(|message| message.id).collect();
        assert_eq!(ids, [10, 15, 20, 30, 31]);
        assert_eq!(state.oldest_message_id(), Some(10));
    }

    #[test]
    fn reading_a_chat_resets_its_unread_badge() {
        let mut state = AppState::default();
        state.set_dialogs(vec![dialog(1, "Alice"), dialog(2, "Bob")]);
        state.dialogs[1].unread_count = 5;
        state.clear_unread(PeerId::user(2).expect("valid peer"));
        assert_eq!(state.dialogs[1].unread_count, 0);
        assert_eq!(state.dialogs[0].unread_count, 0);
    }

    #[test]
    fn editing_updates_only_the_named_bubble() {
        let mut state = AppState::default();
        let peer = PeerId::user(1).expect("valid peer");
        state.set_open(
            0,
            peer,
            vec![
                message_at("old", true, 3, 0, 0),
                message_at("keep", false, 4, 0, 0),
            ],
        );
        let (row, edited) = state
            .edit_cached(peer, 3, "new".into(), "**new**".into())
            .expect("edited message");
        assert_eq!(row, 0);
        assert_eq!(edited.text, "new");
        assert_eq!(edited.rich_text, "**new**");
        assert_eq!(state.messages()[1].text, "keep");
        assert!(state
            .edit_cached(peer, 99, "x".into(), "x".into())
            .is_none());
    }

    #[test]
    fn deleting_removes_the_named_bubble() {
        let mut state = AppState::default();
        let peer = PeerId::user(1).expect("valid peer");
        state.set_open(
            0,
            peer,
            vec![
                message_at("one", false, 1, 0, 0),
                message_at("two", false, 2, 0, 0),
            ],
        );
        assert_eq!(state.remove_message_by_id(peer, 1), Some(0));
        assert_eq!(state.messages().len(), 1);
        assert_eq!(state.messages()[0].text, "two");
        assert_eq!(state.remove_message_by_id(peer, 99), None);
    }

    #[test]
    fn lightbox_prefers_the_full_copy_over_the_preview() {
        let dir = std::env::temp_dir().join(format!("tg-rs-lightbox-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let full = downloader::full_path(&dir, 42);
        std::fs::write(&full, b"full").expect("write full");
        let preview = dir.join("preview.jpg");
        let mut photo = message_at("photo", false, 5, 0, 0);
        photo.media = Some(MediaRef {
            file_id: 42,
            kind: MediaKind::Photo,
        });
        photo.media_path = Some(preview.clone());

        assert_eq!(
            super::lightbox_path(&photo, &dir),
            (Some(full.clone()), true)
        );
        std::fs::remove_file(&full).expect("remove full");
        assert_eq!(super::lightbox_path(&photo, &dir), (Some(preview), false));
    }
}
