//! The immutable view kept by the UI and by worker tests.
//!
//! [`State::apply`] is the single place where a [`Delta`] changes data, which
//! makes deltas easy to unit-test without rendering a single pixel.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

mod previews;

use crate::delta::{Delta, LoginStep, Me, Profile, Settings, Status};
use crate::model::{
    AvatarTarget, Chat, ChatId, ChatKind, DeleteScope, Folder, Message, MsgId, RasterImage,
    SearchHit, SendState, StickerPreview, StickerRef,
};

/// Keep sender photos bounded while sharing one decoded image across messages.
const SENDER_AVATAR_CAP: usize = 256;

/// Deleted message ids remembered per chat so a delayed edit refetch (or
/// a stale history page) cannot resurrect a deleted row. Bounded: the
/// oldest entries fall out first (Telegram ids are never reused, so an
/// evicted tombstone can only matter for very late arrivals).
const TOMBSTONE_CAP: usize = 512;

/// Maximum history rows kept per chat. Unsent rows are always retained.
pub const HISTORY_CAP: usize = 500;

/// Maximum chats whose histories stay resident. Visiting more
/// chats evicts the least-recently-touched sent-only history; the
/// selected chat and chats with unsent rows are never evicted (the bound
/// is soft if every resident chat is protected).
pub const MAX_HISTORY_CHATS: usize = 32;

/// Complete client state visible to the Iced shell.
#[derive(Debug, Clone)]
pub struct State {
    /// Request status for the current feed, independent of the lightbox.
    pub media_loads: HashMap<MsgId, crate::model::MediaLoad>,
    pub chats: Vec<Chat>,
    pub messages: BTreeMap<ChatId, Vec<Message>>,
    /// Recently deleted ids per chat; see [`TOMBSTONE_CAP`].
    tombstones: HashMap<ChatId, VecDeque<MsgId>>,
    /// Visit order of resident histories, least recent first.
    history_order: VecDeque<ChatId>,
    previews: previews::Previews,
    /// Bounded, shared sender photos used by visible group messages.
    ///
    /// Behind an `Arc` so a view clones one pointer instead of the whole map
    /// every frame; updates copy it on write (`Arc::make_mut`).
    pub sender_avatars: Arc<HashMap<i64, Arc<RasterImage>>>,
    sender_avatar_order: VecDeque<i64>,
    /// Lowercase titles, rebuilt on list changes so filtering allocates nothing.
    title_keys: HashMap<ChatId, String>,
    /// Lowercase form of `query`, so per-frame filtering allocates nothing.
    query_key: String,
    pub selected: Option<ChatId>,
    pub folders: Vec<Folder>,
    pub active_folder: i64,
    pub search: Vec<SearchHit>,
    /// Sendable stickers shown by the composer picker.
    pub stickers: Vec<StickerRef>,
    /// Decoded picker thumbnails keyed by the sendable original.
    pub sticker_images: HashMap<String, Arc<RasterImage>>,
    /// Latest available-reactions answer: (chat, message, emoji glyphs).
    /// Single-entry by design; the shell renders it only for its target.
    pub reaction_options: Option<(i64, i64, Vec<String>)>,
    pub query: String,
    /// Epoch of the current query, assigned by the shell on each change.
    search_epoch: u64,
    /// Bumped on every selection change so in-flight relevance-bound
    /// search results are dropped when their chat is left behind.
    selection_epoch: u64,
    pub draft: String,
    pub reply_to: Option<MsgId>,
    pub editing: Option<MsgId>,
    pub typing: Option<String>,
    pub presence: Option<String>,
    pub unread_total: u32,
    pub login: LoginStep,
    pub profile: Option<Profile>,
    pub profile_photo: Option<Arc<RasterImage>>,
    /// Signed-in account from bootstrap `getMe` (None on grammers).
    pub me: Option<Me>,
    /// Currently pinned message of the selected chat (bar + menu state).
    pub pinned_message: Option<Message>,
    pub pinned_chat: Option<ChatId>,
    /// Registered proxies for the Settings proxy page.
    pub proxies: Vec<crate::model::ProxyInfo>,
    pub proxy_settings: crate::proxy::ProxySettings,
    pub proxy_connected: bool,
    pub settings: Settings,
    pub status: Status,
    pub loading: bool,
    pub emoji_open: bool,
    /// Per-chat history bound; the stress workload raises it explicitly.
    history_cap: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            login: LoginStep::Phone,
            media_loads: HashMap::new(),
            status: Status::Online,
            settings: Settings::default(),
            active_folder: 0,
            chats: Vec::new(),
            messages: BTreeMap::new(),
            tombstones: HashMap::new(),
            history_order: VecDeque::new(),
            previews: previews::Previews::default(),
            sender_avatar_order: VecDeque::new(),
            sender_avatars: Arc::new(HashMap::new()),
            title_keys: HashMap::new(),
            query_key: String::new(),
            selected: None,
            folders: Vec::new(),
            search: Vec::new(),
            stickers: Vec::new(),
            sticker_images: HashMap::new(),
            reaction_options: None,
            query: String::new(),
            search_epoch: 0,
            selection_epoch: 0,
            draft: String::new(),
            reply_to: None,
            editing: None,
            typing: None,
            presence: None,
            unread_total: 0,
            profile: None,
            profile_photo: None,
            me: None,
            pinned_message: None,
            pinned_chat: None,
            proxies: Vec::new(),
            proxy_settings: Default::default(),
            proxy_connected: false,
            loading: false,
            emoji_open: false,
            history_cap: HISTORY_CAP,
        }
    }
}

impl State {
    /// Create an empty state with the tdesktop-style defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an empty state with a custom history bound.
    ///
    /// Only the offline stress workload uses this to measure memory beyond the
    /// steady-state cap; application code keeps the default [`HISTORY_CAP`].
    #[must_use]
    pub fn with_history_cap(history_cap: usize) -> Self {
        Self {
            history_cap,
            ..Self::default()
        }
    }

    /// Epoch of the current search query.
    #[must_use]
    pub const fn search_epoch(&self) -> u64 {
        self.search_epoch
    }

    /// Selection epoch, bumped whenever the open chat changes.
    pub(crate) const fn selection_epoch(&self) -> u64 {
        self.selection_epoch
    }

    /// Apply one incremental change.
    pub fn apply(&mut self, delta: Delta) {
        let update_previews = self.previews.record(&delta);
        match delta {
            Delta::Chats(chats) => {
                self.chats = chats;
                Self::sort(&mut self.chats);
                self.chats.truncate(crate::worker::DIALOG_CAP);
                self.index_dialogs();
                self.refresh_folders();
            }
            Delta::ChatsAppend(chats) => {
                for chat in chats {
                    // A live update may already have fresher data for this id.
                    if !self.chats.iter().any(|row| row.id == chat.id) {
                        self.chats.push(chat);
                    }
                }
                Self::sort(&mut self.chats);
                self.chats.truncate(crate::worker::DIALOG_CAP);
                self.index_dialogs();
                self.refresh_folders();
            }
            Delta::ChatUpsert(mut chat) => {
                self.title_keys
                    .insert(chat.id, index_dialog(&mut chat, self.me.as_ref()));
                let id = chat.id;
                self.place_chat(chat);
                if self.chats.len() > crate::worker::DIALOG_CAP {
                    if let Some(evicted) = self.chats.pop() {
                        self.title_keys.remove(&evicted.id);
                    }
                }
                self.refresh_chat_folders(id);
                self.refresh_unread();
            }
            Delta::ChatRemoved(id) => {
                self.chats.retain(|chat| chat.id != id);
                self.title_keys.remove(&id);
                self.search
                    .retain(|hit| hit.chat_id != id || hit.message_id.is_some());
                self.refresh_unread();
            }
            Delta::AvatarReady { target, image } => match target {
                AvatarTarget::Chat(id) => {
                    if let Some(chat) = self
                        .chats
                        .iter_mut()
                        .find(|chat| chat.id == id && chat.kind != ChatKind::Saved)
                    {
                        chat.avatar = Some(image);
                    }
                }
                AvatarTarget::Sender(id) => {
                    let avatars = Arc::make_mut(&mut self.sender_avatars);
                    if !avatars.contains_key(&id) {
                        self.sender_avatar_order.push_back(id);
                    }
                    avatars.insert(id, image);
                    while avatars.len() > SENDER_AVATAR_CAP {
                        let Some(oldest) = self.sender_avatar_order.pop_front() else {
                            break;
                        };
                        avatars.remove(&oldest);
                    }
                }
            },
            Delta::MediaLoads {
                chat_id,
                ids,
                status,
            } => {
                if self.selected == Some(chat_id) {
                    self.media_loads
                        .extend(ids.into_iter().map(|id| (id, status)));
                }
            }
            Delta::FullPhotoReady { .. }
            | Delta::FullPhotoFailed { .. }
            | Delta::PreviewsSeen { .. } => {}
            Delta::Messages {
                chat_id,
                messages,
                prepend,
            } => {
                let mut messages = messages;
                messages
                    .retain(|message| !(message.id > 0 && self.is_tombstoned(chat_id, message.id)));
                self.touch_history(chat_id);
                let feed = self.messages.entry(chat_id).or_default();
                reconcile_history(feed, &mut messages, !prepend);
                if prepend {
                    // Keep the existing copy when a page overlaps an edit/live update.
                    feed.extend(messages);
                    feed.sort_by_key(message_order);
                    feed.dedup_by_key(|message| message.id);
                    // Paging upwards should keep the older page and drop the
                    // newest rows, or loading older messages would be a no-op.
                    trim_history(feed, false, self.history_cap);
                } else {
                    let mut messages = messages;
                    messages.extend(feed.drain(..).filter(|message| message.id < 0));
                    messages.sort_by_key(message_order);
                    messages.dedup_by_key(|message| message.id);
                    *feed = messages;
                    trim_history(feed, true, self.history_cap);
                }
                self.prune_media_loads(chat_id);
            }
            Delta::MessagesAppend { chat_id, messages } => {
                let mut messages = messages;
                messages
                    .retain(|message| !(message.id > 0 && self.is_tombstoned(chat_id, message.id)));
                self.touch_history(chat_id);
                let feed = self.messages.entry(chat_id).or_default();
                reconcile_history(feed, &mut messages, false);
                feed.extend(messages);
                feed.sort_by_key(message_order);
                feed.dedup_by_key(|message| message.id);
                // Appending newer rows keeps the newest end of the window.
                trim_history(feed, true, self.history_cap);
                self.prune_media_loads(chat_id);
            }
            Delta::PageLoadFailed { .. } => {}
            Delta::MessageUpsert(message) => {
                let chat_id = message.chat_id;
                if self.selected == Some(message.chat_id) && !needs_media_load(&message) {
                    self.media_loads.remove(&message.id);
                }
                let tombstoned = message.id > 0 && self.is_tombstoned(message.chat_id, message.id);
                self.touch_history(message.chat_id);
                let feed = self.messages.entry(message.chat_id).or_default();
                if !tombstoned {
                    upsert(feed, message);
                } else if message.random_id != 0 {
                    feed.retain(|row| row.id > 0 || row.random_id != message.random_id);
                }
                trim_history(feed, true, self.history_cap);
                if feed.len() == self.history_cap {
                    self.prune_media_loads(chat_id);
                }
            }
            Delta::MessagesRemoved { scope, ids } => {
                if self.selected.is_some_and(|chat| scope.matches(chat)) {
                    for id in &ids {
                        self.media_loads.remove(id);
                    }
                }
                self.record_tombstones(scope, &ids);
                for (&chat, feed) in &mut self.messages {
                    if scope.matches(chat) {
                        feed.retain(|message| !ids.contains(&message.id));
                    }
                }
            }
            Delta::Reactions {
                chat_id,
                message_id,
                reactions,
            } => {
                if let Some(message) = self
                    .messages
                    .get_mut(&chat_id)
                    .and_then(|feed| feed.iter_mut().find(|row| row.id == message_id))
                {
                    message.reactions = reactions;
                }
            }
            Delta::MessageViews {
                chat_id,
                message_id,
                views,
            } => {
                if let Some(message) = self
                    .messages
                    .get_mut(&chat_id)
                    .and_then(|feed| feed.iter_mut().find(|row| row.id == message_id))
                {
                    message.views = views.max(0);
                }
            }
            Delta::Selected(id) => {
                self.profile_photo = None;
                self.emoji_open = false;
                self.media_loads.clear();
                self.selected = id;
                self.selection_epoch = self.selection_epoch.wrapping_add(1);
            }
            Delta::ChatRead(chat) => {
                if let Some(found) = self.chats.iter_mut().find(|row| row.id == chat) {
                    found.unread = 0;
                    found.unread_mark = false;
                }
                self.refresh_chat_folders(chat);
                self.refresh_unread();
            }
            Delta::CacheCleared => {
                self.previews = previews::Previews::default();
                self.profile_photo = None;
                self.sticker_images.clear();
                self.media_loads.clear();
                for feed in self.messages.values_mut() {
                    for message in feed.iter_mut() {
                        message.media_path = None;
                        message.media_image = None;
                        if let Some(preview @ StickerPreview::Invalid) =
                            message.sticker_preview_mut()
                        {
                            *preview = StickerPreview::Available;
                        }
                    }
                }
                self.sender_avatars = Arc::new(HashMap::new());
                self.sender_avatar_order.clear();
            }
            Delta::Folders(folders) => {
                self.folders = folders;
                self.refresh_folders();
            }
            Delta::ActiveFolder(id) => self.active_folder = id,
            Delta::Search {
                query,
                hits,
                epoch,
                selection_epoch,
            } => {
                // Late results are dropped once the query or the selection
                // has moved on; the epoch check also covers A->B->A, where
                // the query strings match again but the request is stale.
                if epoch == self.search_epoch
                    && selection_epoch == self.selection_epoch
                    && query == self.query
                {
                    self.search = hits;
                    self.include_saved_messages();
                }
            }
            Delta::Query { query, epoch } => {
                self.query_key = query.to_lowercase();
                self.query = query;
                self.search_epoch = epoch;
                // Results for the previous query must not appear under the new one.
                self.search.clear();
            }
            Delta::Stickers(stickers) => {
                self.sticker_images.clear();
                self.stickers = stickers;
            }
            Delta::StickerImage { remote_id, image } => {
                if self.stickers.iter().any(|s| s.remote_id == remote_id) {
                    self.sticker_images.insert(remote_id, image);
                }
            }
            Delta::EmojiClosed => self.emoji_open = false,
            Delta::AvailableReactions { chat, id, emojis } => {
                self.reaction_options = Some((chat, id, emojis));
            }
            Delta::Draft(draft) => self.draft = draft,
            Delta::Reply(id) => self.reply_to = id,
            Delta::Editing(id) => self.editing = id,
            Delta::Typing(name) => self.typing = name,
            Delta::Presence(presence) => self.presence = presence,
            Delta::Unread(total) => self.unread_total = total,
            Delta::Login(step) => self.login = step,
            Delta::SignedOut => {
                // Signing out invalidates account data, not the user's
                // appearance preferences (see DECISIONS.md).
                let settings = self.settings.clone();
                *self = Self::new();
                self.settings = settings;
            }
            Delta::Profile(profile) => {
                if profile.as_ref().map(|p| p.chat_id) != self.profile.as_ref().map(|p| p.chat_id) {
                    self.profile_photo = None;
                }
                self.profile = profile;
            }
            Delta::ProfilePhoto { chat, image } => {
                if self.selected == Some(chat)
                    && self.profile.as_ref().is_some_and(|p| p.chat_id == chat)
                {
                    self.profile_photo = Some(image);
                }
            }
            Delta::Me(me) => {
                // Bootstrap can publish the first page before getMe completes.
                self.me = Some(me);
                self.index_dialogs();
                self.refresh_folders();
                self.include_saved_messages();
            }
            Delta::Proxies(proxies) => self.proxies = proxies,
            Delta::ProxySettings(settings) => self.proxy_settings = settings,
            Delta::ProxyConnected(connected) => self.proxy_connected = connected,
            Delta::ProxyChecked { id, check } => {
                if let Some(proxy) = self.proxies.iter_mut().find(|proxy| proxy.id == id) {
                    proxy.check = check;
                }
            }
            Delta::PinnedMessage { chat_id, message } => {
                self.pinned_chat = Some(chat_id);
                self.pinned_message = message;
            }
            Delta::Settings(settings) => self.settings = settings,
            Delta::Status(status) => self.status = status,
            Delta::Loading(loading) => self.loading = loading,
            Delta::EmojiToggle => self.emoji_open = !self.emoji_open,
            Delta::MenuRights { .. }
            | Delta::MenuReactions { .. }
            | Delta::CopyLink(_)
            | Delta::LoginIdle
            | Delta::LoginError(_)
            | Delta::Toast(_)
            | Delta::ScrollTo { .. } => {}
        }
        if update_previews {
            self.previews.trim(&mut self.messages, self.selected);
        }
    }

    /// Invalidate visible widgets when a background chat displaces their pixels.
    #[must_use]
    pub fn preview_revision(&self) -> u64 {
        self.previews.revision
    }

    /// Visible chats for the active folder, already sorted.
    #[must_use]
    pub fn visible_chats(&self) -> Vec<Chat> {
        self.visible_chat_rows().cloned().collect()
    }

    /// Borrow the matching rows so the sidebar can build just its viewport.
    pub fn visible_chat_rows(&self) -> impl Iterator<Item = &Chat> {
        let query = self.query_key.as_str();
        self.chats
            .iter()
            .filter(|chat| match self.active_folder {
                1 => chat.archived,
                0 => !chat.archived,
                folder => chat.folders.contains(&folder),
            })
            .filter(move |chat| {
                query.is_empty()
                    || self
                        .title_keys
                        .get(&chat.id)
                        .is_some_and(|title| title.contains(query))
            })
    }

    /// Rebuild every chat's folder membership and every counter.
    fn refresh_folders(&mut self) {
        for chat in &mut self.chats {
            assign_folders(chat, &self.folders);
        }
        self.refresh_unread();
    }

    /// Recompute one chat after its unread, archive or mute flag changed.
    fn refresh_chat_folders(&mut self, chat: ChatId) {
        let folders = &self.folders;
        if let Some(row) = self.chats.iter_mut().find(|row| row.id == chat) {
            assign_folders(row, folders);
        }
    }

    /// Drop request state for rows evicted by history paging.
    fn prune_media_loads(&mut self, chat: ChatId) {
        if self.selected == Some(chat) && !self.media_loads.is_empty() {
            if let Some(rows) = self.messages.get(&chat) {
                self.media_loads.retain(|id, _| {
                    rows.iter()
                        .any(|row| row.id == *id && needs_media_load(row))
                });
            }
        }
    }

    /// Count loaded unread chats once per folder, including manual marks.
    fn refresh_unread(&mut self) {
        let index: HashMap<i64, usize> = self
            .folders
            .iter()
            .enumerate()
            .map(|(position, folder)| (folder.id, position))
            .collect();
        let mut totals = vec![0u32; self.folders.len()];
        for chat in &self.chats {
            if chat.unread == 0 && !chat.unread_mark {
                continue;
            }
            let base = i64::from(chat.archived);
            let folders =
                std::iter::once(base).chain(chat.folders.iter().copied().filter(|id| *id > 1));
            for id in folders {
                if let Some(&position) = index.get(&id) {
                    totals[position] += 1;
                }
            }
        }
        for (folder, total) in self.folders.iter_mut().zip(totals) {
            folder.unread = total;
        }
    }

    /// The loaded conversation with the signed-in account, if available.
    #[must_use]
    pub fn saved_messages(&self) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.kind == ChatKind::Saved)
    }

    /// TDLib searches message bodies. Also offer the loaded self-chat by name.
    fn include_saved_messages(&mut self) {
        let query = self.query_key.trim();
        if query.is_empty() {
            return;
        }
        let Some(saved) = self.saved_messages() else {
            return;
        };
        let id = saved.id;
        let matches = self
            .title_keys
            .get(&id)
            .is_some_and(|key| key.contains(query));
        let title = saved.title.clone();
        for hit in self.search.iter_mut().filter(|hit| hit.chat_id == id) {
            hit.title.clone_from(&title);
        }
        if matches {
            self.search
                .retain(|hit| hit.chat_id != id || hit.message_id.is_some());
            self.search.insert(
                0,
                SearchHit {
                    chat_id: id,
                    message_id: None,
                    title,
                    snippet: String::new(),
                },
            );
        }
    }

    fn index_dialogs(&mut self) {
        self.title_keys.clear();
        for chat in &mut self.chats {
            self.title_keys
                .insert(chat.id, index_dialog(chat, self.me.as_ref()));
        }
    }

    /// Open messages for the selected chat.
    pub fn open_messages(&self) -> &[Message] {
        self.selected
            .and_then(|id| self.messages.get(&id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn sort(chats: &mut [Chat]) {
        // TDLib lists are already server-ordered by ChatPosition.order
        // (descending, chat id as tiebreak); sorting those by date would
        // diverge from tdesktop. The pinned+date heuristic is only the
        // fallback for adapters that supply no server order (mock/grammers).
        if chats.iter().any(|chat| chat.order != 0) {
            chats.sort_by(|a, b| b.order.cmp(&a.order).then_with(|| b.id.cmp(&a.id)));
        } else {
            chats.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.date.cmp(&a.date)));
        }
    }

    /// Record a history touch and enforce [`MAX_HISTORY_CHATS`].
    /// Call before inserting into `messages` for `chat`: if the chat is
    /// new and the cache is full, evict least-recently-touched eligible
    /// histories first. Eligible = not selected, not the touched chat,
    /// and no unsent rows (local id or Sending/Failed state).
    fn touch_history(&mut self, chat: ChatId) {
        self.history_order.retain(|id| *id != chat);
        self.history_order.push_back(chat);
        let already_cached = self.messages.contains_key(&chat);
        while !already_cached && self.messages.len() >= MAX_HISTORY_CHATS {
            let position = self.history_order.iter().position(|id| {
                *id != chat
                    && self.selected != Some(*id)
                    && self.messages.get(id).is_some_and(|feed| {
                        feed.iter().all(|row| {
                            row.id > 0
                                && row.state != SendState::Sending
                                && row.state != SendState::Failed
                        })
                    })
            });
            let Some(position) = position else { break };
            let Some(evicted) = self.history_order.remove(position) else {
                break;
            };
            self.messages.remove(&evicted);
        }
    }

    /// Whether this message id was deleted in this chat (see
    /// [`TOMBSTONE_CAP`]); stale copies of it must not re-enter the feed.
    fn is_tombstoned(&self, chat: ChatId, id: MsgId) -> bool {
        self.tombstones
            .get(&chat)
            .is_some_and(|queue| queue.contains(&id))
    }

    /// Remember freshly deleted ids for every chat in the delete scope.
    fn record_tombstones(&mut self, scope: DeleteScope, ids: &[MsgId]) {
        let mut chats: Vec<ChatId> = self.chats.iter().map(|chat| chat.id).collect();
        for id in self.messages.keys() {
            if !chats.contains(id) {
                chats.push(*id);
            }
        }
        // A chat-scoped delete tombstones even if the dialog row has not
        // been loaded yet; the feed guard must not depend on list state.
        if let DeleteScope::Chat(id) = scope {
            if !chats.contains(&id) {
                chats.push(id);
            }
        }
        for chat in chats.into_iter().filter(|chat| scope.matches(*chat)) {
            let queue = self.tombstones.entry(chat).or_default();
            for &id in ids {
                if id > 0 && !queue.contains(&id) {
                    queue.push_back(id);
                }
            }
            while queue.len() > TOMBSTONE_CAP {
                queue.pop_front();
            }
        }
    }

    /// Insert or replace one row without re-sorting the whole list.
    /// A row without a decoded avatar never erases one already shown:
    /// `avatar: None` on a fresh server snapshot means "not decoded
    /// yet", and the replacement image arrives via `AvatarReady`.
    fn place_chat(&mut self, mut chat: Chat) {
        if let Some(index) = self.chats.iter().position(|row| row.id == chat.id) {
            // Keep the shown avatar while a photo exists but has not been
            // decoded yet; a chat reported without a photo clears it.
            if chat.avatar.is_none() && chat.has_photo {
                chat.avatar.clone_from(&self.chats[index].avatar);
            }
            self.chats.remove(index);
        }
        let at = self.chats.partition_point(|row| ordered_before(row, &chat));
        self.chats.insert(at, chat);
    }
}

/// Resolve identity before indexing the display name or applying folder rules.
fn index_dialog(chat: &mut Chat, me: Option<&Me>) -> String {
    if chat.kind == ChatKind::Private
        && me.is_some_and(|me| chat.private_user_id == Some(me.user_id))
    {
        chat.kind = ChatKind::Saved;
    }
    if chat.kind == ChatKind::Saved {
        "Saved Messages".clone_into(&mut chat.title);
        "SM".clone_into(&mut chat.initials);
        chat.online = false;
        chat.verified = false;
        chat.has_photo = false;
        chat.avatar = None;
        return "saved messages\nизбранное".into();
    }
    chat.title.to_lowercase()
}

/// Whether `a` sorts before `b` in the dialog list.
fn ordered_before(a: &Chat, b: &Chat) -> bool {
    if a.order != 0 || b.order != 0 {
        return match b.order.cmp(&a.order) {
            std::cmp::Ordering::Equal => b.id < a.id,
            std::cmp::Ordering::Less => true,
            std::cmp::Ordering::Greater => false,
        };
    }
    match b.pinned.cmp(&a.pinned) {
        std::cmp::Ordering::Equal => b.date < a.date,
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
    }
}

/// Apply one server position to a row, mirroring how `map_chat`
/// derives the same fields from a full chat snapshot: membership in
/// `server_folders` (order 0 removes the list), `archived` from the
/// archive list, the sort `order` from the main list (archive list
/// only when the chat is not in main), and pinning. A main-list patch
/// is authoritative for the pin flag; folder/archive patches can only
/// set it (the row model does not track pins per list).
pub(crate) fn apply_position(chat: &mut Chat, patch: &crate::model::ChatPositionPatch) {
    use crate::model::ChatListKind;
    let list_id = patch.list.folder_id();
    if patch.order == 0 {
        chat.server_folders.retain(|id| *id != list_id);
        match patch.list {
            ChatListKind::Main => {
                if chat.server_folders.contains(&1) {
                    chat.archived = true;
                }
                chat.order = 0;
            }
            ChatListKind::Archive => {
                chat.archived = chat.server_folders.contains(&1);
            }
            ChatListKind::Folder(_) => {}
        }
    } else {
        if !chat.server_folders.contains(&list_id) {
            chat.server_folders.push(list_id);
        }
        match patch.list {
            ChatListKind::Main => {
                chat.archived = false;
                chat.order = patch.order;
            }
            ChatListKind::Archive => {
                chat.archived = true;
                if !chat.server_folders.contains(&0) {
                    chat.order = patch.order;
                }
            }
            ChatListKind::Folder(_) => {}
        }
    }
    if patch.pinned {
        chat.pinned = true;
    } else if matches!(patch.list, ChatListKind::Main) {
        chat.pinned = false;
    }
}

/// Apply a list enter/leave event: membership and the archived flag
/// only — no order or pin change (those ride position events).
pub(crate) fn apply_list_membership(
    chat: &mut Chat,
    list: crate::model::ChatListKind,
    added: bool,
) {
    use crate::model::ChatListKind;
    let list_id = list.folder_id();
    if added {
        if !chat.server_folders.contains(&list_id) {
            chat.server_folders.push(list_id);
        }
    } else {
        chat.server_folders.retain(|id| *id != list_id);
    }
    match list {
        ChatListKind::Main => {
            if added {
                chat.archived = false;
            } else if chat.server_folders.contains(&1) {
                chat.archived = true;
            }
        }
        ChatListKind::Archive => {
            if added {
                chat.archived = true;
            } else {
                chat.archived = chat.server_folders.contains(&1);
            }
        }
        ChatListKind::Folder(_) => {}
    }
}

/// Rebuild one chat's folder membership from the current folder rules.
///
/// Server-supplied memberships (`server_folders`, from `TDLib` list
/// positions) are kept alongside rule matches: a chat manually placed in
/// a folder may not match any rule, while a rule-derived membership
/// (e.g. an unread-only folder) must still drop out when its rule stops
/// matching.
fn assign_folders(chat: &mut Chat, folders: &[Folder]) {
    chat.folders.clear();
    if !chat.archived {
        chat.folders.push(0);
    }
    for id in chat.server_folders.iter().copied().filter(|id| *id > 1) {
        if !chat.folders.contains(&id) {
            chat.folders.push(id);
        }
    }
    for folder in folders.iter().filter(|folder| folder.id > 1) {
        if matches_folder(chat, folder) && !chat.folders.contains(&folder.id) {
            chat.folders.push(folder.id);
        }
    }
}

fn matches_folder(chat: &Chat, folder: &Folder) -> bool {
    if folder.exclude_peers.contains(&chat.id)
        || (folder.exclude_archived && chat.archived)
        || (folder.exclude_muted && chat.muted)
        || (folder.exclude_read && chat.unread == 0 && !chat.unread_mark)
    {
        return false;
    }
    if !folder.include_peers.is_empty() {
        return folder.include_peers.contains(&chat.id);
    }
    let has_categories =
        folder.contacts || folder.non_contacts || folder.bots || folder.groups || folder.broadcasts;
    if !has_categories {
        return true;
    }
    (folder.contacts && chat.is_contact)
        || (folder.non_contacts
            && !chat.is_contact
            && !chat.is_bot
            && chat.kind == crate::model::ChatKind::Private)
        || (folder.bots && chat.is_bot)
        || (folder.groups && chat.kind == crate::model::ChatKind::Group)
        || (folder.broadcasts && chat.kind == crate::model::ChatKind::Channel)
}

fn needs_media_load(row: &Message) -> bool {
    match row.media {
        Some(crate::model::MediaKind::Photo) => row.media_image.is_none(),
        Some(crate::model::MediaKind::Sticker) | None => false,
        Some(_) => row.media_path.is_none(),
    }
}

fn reconcile_history(feed: &mut Vec<Message>, page: &mut [Message], replace: bool) {
    for row in page.iter_mut().filter(|row| row.outgoing && row.id > 0) {
        if row.random_id != 0 {
            feed.retain(|old| old.id > 0 || old.random_id != row.random_id);
        } else if replace {
            if let Some(old) = feed.iter().find(|old| old.id == row.id) {
                row.random_id = old.random_id;
            }
        }
    }
}

fn upsert(feed: &mut Vec<Message>, mut message: Message) {
    if message.random_id != 0 {
        if let Some(index) = feed
            .iter()
            .position(|row| row.random_id == message.random_id)
        {
            let old = &feed[index];
            if old.id != message.id {
                // A late direct response cannot supersede a terminal server id.
                if old.id > 0 && matches!(old.state, SendState::Sent | SendState::Read) {
                    return;
                }
                feed.remove(index);
                if let Some(server) = feed.iter_mut().find(|row| row.id == message.id) {
                    // The ACK carries identity; the server copy owns content and pixels.
                    server.random_id = message.random_id;
                    if server.state != SendState::Read {
                        server.state = message.state;
                    }
                    server.date = message.date;
                    return;
                }
            }
        }
    }
    if let Some(old) = feed.iter_mut().find(|row| row.id == message.id) {
        if message.random_id == 0 {
            message.random_id = old.random_id;
        }
        let moved = message_order(old) != message_order(&message);
        *old = message;
        if moved {
            feed.sort_by_key(message_order);
        }
        return;
    }
    let append = feed
        .last()
        .is_none_or(|last| message_order(last) <= message_order(&message));
    feed.push(message);
    if !append {
        feed.sort_by_key(message_order);
    }
}

const fn message_order(message: &Message) -> (bool, i64, MsgId) {
    if message.id < 0 {
        (true, message.date, message.id)
    } else {
        (false, 0, message.id)
    }
}

/// Bound one chat's history to `cap`.
///
/// `keep_newest` is true for a fresh page or a live update: the oldest rows go.
/// For a prepended page the newest rows go instead, so paging upwards makes
/// progress. Unsent rows (negative ids) are never dropped.
fn trim_history(feed: &mut Vec<Message>, keep_newest: bool, cap: usize) {
    if feed.len() <= cap {
        return;
    }
    let excess = feed.len() - cap;
    if keep_newest {
        feed.drain(..excess);
    } else {
        let positive = feed.iter().take_while(|message| message.id > 0).count();
        let start = positive.saturating_sub(excess);
        feed.drain(start..positive);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        AvatarTarget, ChatKind, DeleteScope, Preview, RasterImage, Reaction, SearchHit, SendState,
    };

    fn chat(id: i64, date: i64, pinned: bool) -> Chat {
        Chat {
            id,
            title: format!("Chat {id}"),
            kind: ChatKind::Private,
            private_user_id: None,
            is_contact: false,
            is_bot: false,
            initials: "C".into(),
            color: 0,
            avatar: None,
            preview: Preview::Empty,
            preview_outgoing: false,
            preview_read: false,
            verified: false,
            date,
            unread: 0,
            pinned,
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

    fn message(id: i64, chat_id: i64, random_id: i64) -> Message {
        Message {
            id,
            chat_id,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0,
            text: "hi".into(),
            rich_text: None,
            detail: None,
            date: id,
            outgoing: true,
            state: SendState::Sending,
            reply: None,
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
        }
    }

    #[test]
    fn resident_histories_stay_bounded_and_protect_unsent_rows() {
        fn sent(id: i64, chat_id: i64) -> Message {
            Message {
                state: SendState::Sent,
                ..message(id, chat_id, 0)
            }
        }
        let mut state = State::new();
        state.selected = Some(1);
        for chat in 1..=40 {
            state.apply(Delta::Messages {
                chat_id: chat,
                messages: vec![sent(chat, chat)],
                prepend: false,
            });
        }
        assert!(
            state.messages.len() <= MAX_HISTORY_CHATS,
            "resident histories bounded, got {}",
            state.messages.len()
        );
        assert!(state.messages.contains_key(&1), "selected chat retained");
        assert!(state.messages.contains_key(&40), "freshest chat retained");

        // A chat holding an unsent row is never evicted, even when oldest:
        // touch it first, then flood with other chats.
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(-5, 1, 55)],
            prepend: false,
        });
        for chat in 2..=40 {
            state.apply(Delta::Messages {
                chat_id: chat,
                messages: vec![sent(chat, chat)],
                prepend: false,
            });
        }
        assert!(
            state.messages.contains_key(&1),
            "unsent rows pin their chat: {:?}",
            state.messages.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn out_of_order_acknowledgements_keep_the_server_order() {
        let mut state = State::new();
        for (id, random_id) in [(-11, 11), (-22, 22), (32, 22), (31, 11)] {
            state.apply(Delta::MessageUpsert(Message {
                id,
                random_id,
                ..message(0, 10, 0)
            }));
        }
        assert_eq!(
            state.messages[&10].iter().map(|m| m.id).collect::<Vec<_>>(),
            [31, 32]
        );
    }

    #[test]
    fn live_dialog_inserts_obey_the_cache_limit() {
        let mut state = State::new();
        state.apply(Delta::Chats(
            (1..=1000).map(|id| chat(id, id, false)).collect(),
        ));
        state.apply(Delta::ChatUpsert(chat(1001, 1001, false)));
        state.apply(Delta::ChatsAppend(vec![chat(1002, 1002, false)]));
        assert_eq!(state.chats.len(), crate::worker::DIALOG_CAP);
        assert_eq!(state.chats[0].id, 1002);
    }

    #[test]
    fn outgoing_echo_from_another_device_survives_an_identical_local_send() {
        let mut state = State::new();
        let local = message(-99, 10, 99);
        let other = Message {
            id: 50,
            random_id: 0,
            state: SendState::Sent,
            ..local.clone()
        };
        state.apply(Delta::MessageUpsert(local.clone()));
        state.apply(Delta::MessageUpsert(other));
        state.apply(Delta::MessageUpsert(Message {
            id: 51,
            state: SendState::Sent,
            ..local
        }));
        let ids = state.messages[&10]
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [50, 51], "same content and time do not prove identity");
    }

    #[test]
    fn optimistic_server_and_ack_copies_of_one_send_merge_to_one_row() {
        // Order 1: optimistic (-99) -> server NewMessage (id 50, no random
        // id) -> acknowledgement (id 50, carries the random id) -> the
        // direct send response (local id 77, same random id). Every order
        // must converge to a single row.
        let mut state = State::new();
        let optimistic = Message {
            id: -99,
            state: SendState::Sending,
            random_id: 99,
            text: "hi".into(),
            ..message(0, 10, 0)
        };
        state.apply(Delta::MessageUpsert(optimistic.clone()));

        let server = Message {
            id: 50,
            random_id: 0,
            text: "hi".into(),
            ..message(0, 10, 0)
        };
        state.apply(Delta::MessageUpsert(server));

        let mut acked = optimistic.clone();
        acked.id = 50;
        acked.state = SendState::Sent;
        state.apply(Delta::MessageUpsert(acked));

        let feed = &state.messages[&10];
        assert_eq!(feed.len(), 1, "ack merged the copies: {feed:?}");
        assert_eq!(feed[0].id, 50);

        // The direct-response copy (local id) must not reappear as a row.
        let mut direct = optimistic;
        direct.id = 77;
        direct.state = SendState::Sent;
        state.apply(Delta::MessageUpsert(direct));
        let feed = &state.messages[&10];
        assert_eq!(feed.len(), 1, "direct copy merged by random id: {feed:?}");
        assert_eq!(feed[0].id, 50, "late local response replaced the server id");
    }

    #[test]
    fn outgoing_history_with_a_send_token_replaces_the_placeholder() {
        let mut state = State::new();
        state.apply(Delta::MessageUpsert(message(-77, 10, 77)));
        state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![Message {
                state: SendState::Sent,
                ..message(55, 10, 77)
            }],
            prepend: false,
        });
        assert_eq!(state.messages[&10].len(), 1);
        assert_eq!(state.messages[&10][0].id, 55);
    }

    #[test]
    fn outgoing_ack_preserves_an_existing_server_row_and_late_echo_keeps_the_token() {
        let mut state = State::new();
        state.apply(Delta::MessageUpsert(message(-77, 10, 77)));
        let mut server = message(55, 10, 0);
        server.state = SendState::Sent;
        server.views = 12;
        state.apply(Delta::MessageUpsert(server.clone()));
        state.apply(Delta::MessageUpsert(Message {
            state: SendState::Sent,
            ..message(55, 10, 77)
        }));
        assert_eq!(state.messages[&10][0].views, 12);
        state.apply(Delta::MessageUpsert(server));
        assert_eq!(state.messages[&10][0].random_id, 77);
    }

    #[test]
    fn a_late_edited_refetch_does_not_resurrect_a_deleted_message() {
        // Edit -> delayed refetch -> delete -> late Edited upsert: the
        // tombstone from the delete must swallow the stale copy.
        let mut state = State::new();
        state.apply(Delta::MessageUpsert(message(5, 10, 0)));
        state.apply(Delta::MessagesRemoved {
            scope: DeleteScope::Chat(10),
            ids: vec![5],
        });
        assert_eq!(state.messages[&10].len(), 0);

        let mut late_edit = message(5, 10, 0);
        late_edit.text = "edited meanwhile".into();
        state.apply(Delta::MessageUpsert(late_edit));
        assert!(
            state.messages[&10].is_empty(),
            "tombstoned message must not come back: {:?}",
            state.messages[&10]
        );

        // A fresh history page carrying the same id is filtered too.
        state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![message(5, 10, 0), message(6, 10, 0)],
            prepend: false,
        });
        let ids: Vec<_> = state.messages[&10].iter().map(|row| row.id).collect();
        assert_eq!(ids, vec![6]);
    }

    #[test]
    fn tombstones_are_bounded_per_chat() {
        let mut state = State::new();
        state.apply(Delta::MessagesRemoved {
            scope: DeleteScope::Chat(10),
            ids: (1..=600).collect(),
        });

        // Newest deletions are still tombstoned.
        state.apply(Delta::MessageUpsert(message(600, 10, 0)));
        assert_eq!(state.messages[&10].len(), 0);

        // The oldest fell out of the bounded set and may reappear.
        state.apply(Delta::MessageUpsert(message(1, 10, 0)));
        assert_eq!(state.messages[&10].len(), 1);
        assert_eq!(state.messages[&10][0].id, 1);
    }

    #[test]
    fn a_chat_upsert_without_an_avatar_keeps_the_decoded_one() {
        let mut state = State::new();
        let image = Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from(vec![9, 9, 9, 255]),
        });
        let mut row = chat(1, 10, false);
        row.avatar = Some(image.clone());
        state.apply(Delta::Chats(vec![row]));

        let mut refreshed = chat(1, 20, false);
        refreshed.avatar = None;
        state.apply(Delta::ChatUpsert(refreshed));
        assert_eq!(
            state.chats[0].avatar,
            Some(image),
            "decoded avatar survives"
        );
        assert_eq!(state.chats[0].date, 20, "other fields still refresh");
    }

    #[test]
    fn a_chat_without_a_photo_clears_the_shown_avatar() {
        let mut state = State::new();
        let image = Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from(vec![9, 9, 9, 255]),
        });
        let mut row = chat(1, 10, false);
        row.avatar = Some(image);
        state.apply(Delta::Chats(vec![row]));

        // has_photo=true (helper default) keeps it; false clears it.
        let mut refreshed = chat(1, 20, false);
        refreshed.has_photo = false;
        state.apply(Delta::ChatUpsert(refreshed));
        assert_eq!(state.chats[0].avatar, None);
    }

    #[test]
    fn an_upsert_moves_the_row_into_date_order_without_duplicates() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![
            chat(1, 10, false),
            chat(2, 20, false),
            chat(3, 30, false),
        ]));
        let ids = |state: &State| state.chats.iter().map(|row| row.id).collect::<Vec<_>>();
        assert_eq!(ids(&state), vec![3, 2, 1]);

        let mut bumped = chat(1, 40, false);
        bumped.unread = 2;
        state.apply(Delta::ChatUpsert(bumped));
        assert_eq!(ids(&state), vec![1, 3, 2]);
        assert_eq!(state.chats[0].unread, 2);

        state.apply(Delta::ChatUpsert(chat(2, 1, true)));
        assert_eq!(ids(&state), vec![2, 1, 3]);
    }

    #[test]
    fn server_order_wins_over_last_message_date() {
        let mut state = State::new();
        let mut older_but_higher_order = chat(1, 100, false);
        older_but_higher_order.order = 9;
        let mut newer_but_lower_order = chat(2, 1, false);
        newer_but_lower_order.order = 5;
        state.apply(Delta::Chats(vec![
            newer_but_lower_order,
            older_but_higher_order,
        ]));
        let ids: Vec<_> = state.chats.iter().map(|row| row.id).collect();
        assert_eq!(ids, vec![1, 2]);

        // A position update reorders through the same server key.
        let mut bumped = chat(2, 1, false);
        bumped.order = 10;
        state.apply(Delta::ChatUpsert(bumped));
        let ids: Vec<_> = state.chats.iter().map(|row| row.id).collect();
        assert_eq!(ids, vec![2, 1]);
    }

    #[test]
    fn appended_dialog_pages_extend_the_list_without_replacing_live_rows() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![chat(1, 10, false)]));

        state.apply(Delta::ChatsAppend(vec![
            chat(2, 20, false),
            chat(1, 99, false),
        ]));

        assert_eq!(
            state.chats.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert_eq!(state.chats[1].date, 10, "an existing row keeps live data");
    }

    #[test]
    fn a_late_search_result_for_an_old_query_is_ignored() {
        let mut state = State::new();
        state.apply(Delta::Query {
            query: "new".into(),
            epoch: 1,
        });
        let hit = SearchHit {
            chat_id: 1,
            message_id: Some(2),
            title: "Old".into(),
            snippet: "old".into(),
        };

        state.apply(Delta::Search {
            query: "old".into(),
            hits: vec![hit.clone()],
            epoch: 0,
            selection_epoch: 0,
        });
        assert_eq!(state.search.len(), 0);

        state.apply(Delta::Search {
            query: "new".into(),
            hits: vec![hit.clone()],
            epoch: 1,
            selection_epoch: 0,
        });
        assert_eq!(state.search, vec![hit]);

        state.apply(Delta::Query {
            query: "newer".into(),
            epoch: 2,
        });
        assert_eq!(state.search.len(), 0);
    }

    #[test]
    fn a_late_search_result_after_returning_to_the_same_query_is_ignored() {
        // A -> B -> A: the strings match again, but the result belongs to
        // the first A request and must not replace the second one's.
        let mut state = State::new();
        state.apply(Delta::Query {
            query: "a".into(),
            epoch: 1,
        });
        state.apply(Delta::Query {
            query: "ab".into(),
            epoch: 2,
        });
        state.apply(Delta::Query {
            query: "a".into(),
            epoch: 3,
        });
        let stale = SearchHit {
            chat_id: 1,
            message_id: Some(1),
            title: "stale".into(),
            snippet: "first a".into(),
        };
        let fresh = SearchHit {
            chat_id: 2,
            message_id: Some(2),
            title: "fresh".into(),
            snippet: "second a".into(),
        };

        state.apply(Delta::Search {
            query: "a".into(),
            hits: vec![stale],
            epoch: 1,
            selection_epoch: 0,
        });
        assert!(state.search.is_empty(), "stale epoch must be dropped");

        state.apply(Delta::Search {
            query: "a".into(),
            hits: vec![fresh.clone()],
            epoch: 3,
            selection_epoch: 0,
        });
        assert_eq!(state.search, vec![fresh]);
    }

    #[test]
    fn a_search_result_after_a_selection_change_is_ignored() {
        // In-chat hits are relevance-bound: selecting another chat while a
        // search is in flight invalidates its epoch.
        let mut state = State::new();
        state.apply(Delta::Query {
            query: "a".into(),
            epoch: 1,
        });
        state.apply(Delta::Selected(Some(10)));
        let hit = SearchHit {
            chat_id: 10,
            message_id: Some(1),
            title: "old chat".into(),
            snippet: "hit".into(),
        };

        state.apply(Delta::Search {
            query: "a".into(),
            hits: vec![hit],
            epoch: 1,
            selection_epoch: 0,
        });
        assert_eq!(state.search.len(), 0);
    }

    #[test]
    fn a_stickers_delta_replaces_the_picker_contents() {
        let mut state = State::new();
        let sticker = crate::model::StickerRef {
            emoji: "🐱".into(),
            has_preview: true,
            remote_id: "remote-cat".into(),
            width: 512,
            height: 512,
        };
        state.apply(Delta::Stickers(vec![sticker.clone()]));
        assert_eq!(state.stickers, vec![sticker]);
        state.apply(Delta::Stickers(Vec::new()));
        assert_eq!(state.stickers.len(), 0);
    }

    #[test]
    fn a_views_update_changes_only_the_loaded_message() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 10,
            messages: vec![message(1, 10, 0)],
            prepend: false,
        });

        state.apply(Delta::MessageViews {
            chat_id: 10,
            message_id: 1,
            views: 42,
        });
        assert_eq!(state.messages[&10][0].views, 42);

        // Unknown chats/messages are ignored, never created.
        state.apply(Delta::MessageViews {
            chat_id: 10,
            message_id: 99,
            views: 7,
        });
        state.apply(Delta::MessageViews {
            chat_id: 77,
            message_id: 1,
            views: 7,
        });
        assert_eq!(state.messages[&10].len(), 1);
        assert_eq!(state.messages[&10][0].views, 42);
        assert!(!state.messages.contains_key(&77));
    }

    #[test]
    fn saved_messages_follow_the_private_peer_across_pages_and_account_changes() {
        let mut state = State::new();
        let me = Me {
            user_id: 42,
            name: "Alex".into(),
            username: String::new(),
            phone: String::new(),
            initials: "A".into(),
        };
        let own = Chat {
            private_user_id: Some(42),
            title: me.name.clone(),
            online: true,
            verified: true,
            ..chat(7, 3, false)
        };
        let peer = Chat {
            private_user_id: Some(7),
            title: me.name.clone(),
            ..chat(42, 2, false)
        };
        state.apply(Delta::Chats(vec![own.clone(), peer]));
        state.apply(Delta::Query {
            query: "sAvEd".into(),
            epoch: 1,
        });
        assert!(state.visible_chats().is_empty());
        state.apply(Delta::Me(me));
        let rows = state.visible_chats();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, 7);
        assert_eq!(rows[0].kind, ChatKind::Saved);
        assert_eq!(rows[0].title, "Saved Messages");
        assert!(!rows[0].online && !rows[0].verified);
        assert_eq!(state.chats[1].kind, ChatKind::Private);
        state.apply(Delta::AvatarReady {
            target: AvatarTarget::Chat(7),
            image: Arc::new(RasterImage {
                width: 1,
                height: 1,
                rgba: Arc::from([0; 4]),
            }),
        });
        assert!(state.saved_messages().unwrap().avatar.is_none());

        state.apply(Delta::Chats(Vec::new()));
        state.apply(Delta::ChatsAppend(vec![own.clone()]));
        assert_eq!(state.visible_chats(), rows);
        state.apply(Delta::Chats(vec![own.clone()]));
        assert_eq!(state.visible_chats(), rows);
        state.apply(Delta::SignedOut);
        state.apply(Delta::Chats(vec![own]));
        assert_eq!(state.chats[0].kind, ChatKind::Private);
    }

    #[test]
    fn saved_search_keeps_message_links_and_only_one_chat_shortcut() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![Chat {
            kind: ChatKind::Saved,
            ..chat(7, 1, false)
        }]));
        state.apply(Delta::Query {
            query: "Избранное".into(),
            epoch: 1,
        });
        let hit = |message_id| SearchHit {
            chat_id: 7,
            message_id,
            title: "Old name".into(),
            snippet: String::new(),
        };
        state.apply(Delta::Search {
            query: state.query.clone(),
            epoch: 1,
            selection_epoch: state.selection_epoch(),
            hits: vec![hit(Some(15)), hit(None)],
        });
        assert_eq!(state.search.len(), 2);
        assert_eq!(state.search[0].message_id, None);
        assert_eq!(state.search[1].message_id, Some(15));
        assert!(state.search.iter().all(|hit| hit.title == "Saved Messages"));
        state.apply(Delta::ChatRemoved(7));
        assert!(state.search.iter().all(|hit| hit.message_id.is_some()));
    }

    #[test]
    fn a_rename_updates_the_search_key_and_removal_drops_it() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![chat(1, 1, false), chat(2, 2, false)]));
        state.apply(Delta::Query {
            query: "chat 1".into(),
            epoch: 1,
        });
        assert_eq!(state.visible_chats().len(), 1);

        let mut renamed = chat(1, 1, false);
        renamed.title = "Team Standup".into();
        state.apply(Delta::ChatUpsert(renamed));
        state.apply(Delta::Query {
            query: "standup".into(),
            epoch: 2,
        });
        assert_eq!(state.visible_chats().len(), 1);
        state.apply(Delta::Query {
            query: "chat 1".into(),
            epoch: 3,
        });
        assert_eq!(state.visible_chats().len(), 0);

        state.apply(Delta::ChatRemoved(1));
        state.apply(Delta::Query {
            query: "standup".into(),
            epoch: 4,
        });
        assert_eq!(state.visible_chats().len(), 0);
    }

    #[test]
    fn folder_badges_count_loaded_chats_once_across_pages_filters_and_moves() {
        let mut state = State::new();
        state.apply(Delta::Folders(vec![
            Folder::default(),
            Folder {
                id: 1,
                archived: true,
                ..Folder::default()
            },
            Folder {
                id: 2,
                exclude_muted: true,
                exclude_archived: true,
                ..Folder::default()
            },
            Folder {
                id: 3,
                include_peers: vec![1, 3],
                ..Folder::default()
            },
        ]));
        let counts = |s: &State| s.folders.iter().map(|f| f.unread).collect::<Vec<_>>();
        let mut busy = chat(1, 1, false);
        busy.unread = 100;
        busy.unread_mark = true;
        busy.server_folders = vec![0, 3, 3];
        state.apply(Delta::Chats(vec![busy.clone()]));
        assert_eq!(counts(&state), [1, 0, 1, 1]);
        assert_eq!(state.chats[0].unread, 100);

        let mut marked = chat(2, 2, false);
        marked.unread_mark = true;
        let mut archived = chat(3, 3, false);
        archived.archived = true;
        archived.unread = 17;
        let mut muted = chat(4, 4, false);
        muted.muted = true;
        muted.unread = 2;
        state.apply(Delta::ChatsAppend(vec![
            busy.clone(),
            marked,
            archived,
            muted,
            chat(5, 5, false),
        ]));
        assert_eq!(counts(&state), [3, 1, 2, 2]);
        busy.archived = true;
        state.apply(Delta::ChatUpsert(busy));
        assert_eq!(counts(&state), [2, 2, 1, 2]);
        state.apply(Delta::ChatRead(1));
        assert_eq!(counts(&state), [2, 1, 1, 1]);
        state.apply(Delta::ChatRead(2));
        assert_eq!(counts(&state), [1, 1, 0, 1]);
        state.apply(Delta::ChatRemoved(3));
        assert_eq!(counts(&state), [1, 0, 0, 0]);
    }

    #[test]
    fn a_read_chat_leaves_an_unread_only_folder() {
        let mut state = State::new();
        let mut row = chat(1, 1, false);
        row.unread = 3;
        state.apply(Delta::Chats(vec![row]));
        state.apply(Delta::Folders(vec![Folder {
            id: 2,
            exclude_read: true,
            ..Folder::default()
        }]));
        assert_eq!(state.chats[0].folders, vec![0, 2]);
        assert_eq!(state.folders[0].unread, 1);

        state.apply(Delta::ChatRead(1));
        assert_eq!(state.chats[0].folders, vec![0]);
        assert_eq!(state.folders[0].unread, 0);
    }

    #[test]
    fn chat_read_clears_the_badge_and_folder_counter() {
        let mut state = State::new();
        state.apply(Delta::Folders(vec![
            Folder {
                id: 0,
                title: "All Chats".into(),
                ..Folder::default()
            },
            Folder {
                id: 1,
                title: "Archived".into(),
                archived: true,
                ..Folder::default()
            },
        ]));
        let mut row = chat(1, 10, false);
        row.unread = 4;
        state.apply(Delta::Chats(vec![row]));
        assert_eq!(state.folders[0].unread, 1);
        state.apply(Delta::ChatRead(1));
        assert_eq!(state.chats[0].unread, 0);
        assert!(!state.chats[0].unread_mark);
        assert_eq!(state.folders[0].unread, 0);
    }

    #[test]
    fn pinned_sort_and_folder_filter() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![
            chat(1, 20, false),
            chat(2, 10, true),
            chat(3, 30, false),
        ]));
        assert_eq!(state.visible_chats()[0].id, 2);
        state.apply(Delta::ActiveFolder(1));
        assert_eq!(state.visible_chats().len(), 0);
    }

    #[test]
    fn avatar_updates_reach_chat_rows_and_visible_group_senders() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![chat(1, 1, false)]));
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(7, 1, 0)],
            prepend: false,
        });
        let avatar = Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from([1, 2, 3, 4]),
        });

        state.apply(Delta::AvatarReady {
            target: AvatarTarget::Chat(1),
            image: Arc::clone(&avatar),
        });
        state.apply(Delta::AvatarReady {
            target: AvatarTarget::Sender(1),
            image: Arc::clone(&avatar),
        });

        assert_eq!(state.chats[0].avatar.as_deref(), Some(avatar.as_ref()));
        assert_eq!(state.sender_avatars.get(&1), Some(&avatar));
    }

    #[test]
    fn clearing_the_cache_drops_every_decoded_path_and_sender_photo() {
        let mut state = State::new();
        let mut row = message(7, 1, 0);
        row.media = Some(crate::model::MediaKind::Photo);
        row.media_path = Some(std::path::PathBuf::from("media/7.jpg"));
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![row],
            prepend: false,
        });
        let avatar = Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from([1, 2, 3, 4]),
        });
        state.apply(Delta::AvatarReady {
            target: AvatarTarget::Sender(2),
            image: avatar,
        });

        state.apply(Delta::CacheCleared);

        assert!(state.messages[&1][0].media_path.is_none());
        assert!(state.messages[&1][0].media.is_some());
        assert!(state.sender_avatars.is_empty());
    }

    #[test]
    fn custom_folder_includes_explicit_peers_and_exclusions_override() {
        let mut state = State::new();
        state.apply(Delta::Chats(vec![
            chat(1, 1, false),
            chat(2, 2, false),
            chat(3, 3, false),
        ]));
        state.apply(Delta::Folders(vec![Folder {
            id: 2,
            include_peers: vec![1, 2],
            exclude_peers: vec![2],
            contacts: true,
            ..Folder::default()
        }]));
        state.apply(Delta::ActiveFolder(2));
        assert_eq!(
            state
                .visible_chats()
                .iter()
                .map(|chat| chat.id)
                .collect::<Vec<_>>(),
            vec![1]
        );
        state.apply(Delta::ChatRemoved(1));
        assert_eq!(
            state
                .folders
                .iter()
                .find(|folder| folder.id == 2)
                .map(|folder| folder.unread),
            Some(0)
        );
    }

    #[test]
    fn custom_folder_category_flags_and_empty_category_set_are_supported() {
        let mut contact = chat(1, 1, false);
        contact.is_contact = true;
        contact.unread = 1;
        let mut bot = chat(2, 2, false);
        bot.is_bot = true;
        bot.unread = 2;
        let group = Chat {
            id: 3,
            kind: ChatKind::Group,
            ..chat(3, 3, false)
        };
        let mut archived = chat(4, 4, false);
        archived.archived = true;
        archived.unread = 2;
        let mut non_contact = chat(5, 5, false);
        non_contact.muted = true;
        let channel = Chat {
            id: 6,
            kind: ChatKind::Channel,
            ..chat(6, 6, false)
        };
        let mut unread_mark = chat(7, 7, false);
        unread_mark.unread_mark = true;
        let mut state = State::new();
        state.apply(Delta::Chats(vec![
            contact,
            bot,
            group,
            archived,
            non_contact,
            channel,
            unread_mark,
        ]));
        state.apply(Delta::Folders(vec![
            Folder {
                id: 2,
                contacts: true,
                non_contacts: true,
                bots: true,
                groups: true,
                broadcasts: true,
                exclude_archived: true,
                exclude_muted: true,
                ..Folder::default()
            },
            Folder {
                id: 3,
                exclude_peers: vec![2],
                exclude_read: true,
                exclude_muted: true,
                ..Folder::default()
            },
        ]));
        state.apply(Delta::ActiveFolder(2));
        assert_eq!(
            state
                .visible_chats()
                .iter()
                .map(|chat| chat.id)
                .collect::<Vec<_>>(),
            vec![7, 6, 3, 2, 1]
        );
        assert_eq!(
            state
                .folders
                .iter()
                .find(|folder| folder.id == 2)
                .map(|folder| folder.unread),
            // Contact, bot and manually marked chat.
            Some(3)
        );
        state.apply(Delta::ActiveFolder(3));
        assert_eq!(
            state
                .visible_chats()
                .iter()
                .map(|chat| chat.id)
                .collect::<Vec<_>>(),
            vec![7, 4, 1]
        );
    }

    #[test]
    fn an_older_upsert_is_inserted_in_order() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(5, 1, 0), message(9, 1, 0)],
            prepend: false,
        });

        state.apply(Delta::MessageUpsert(message(7, 1, 0)));

        assert_eq!(
            state.messages[&1]
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            vec![5, 7, 9]
        );
    }

    #[test]
    fn optimistic_message_is_replaced_by_random_id() {
        let mut state = State::new();
        state.apply(Delta::MessageUpsert(message(-1, 5, 99)));
        state.apply(Delta::MessageUpsert(message(42, 5, 99)));
        assert_eq!(state.messages[&5].len(), 1);
        assert_eq!(state.messages[&5][0].id, 42);
    }

    #[test]
    fn prepend_deduplicates_and_upsert_edits() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(2, 1, 0)],
            prepend: false,
        });
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(2, 1, 0), message(1, 1, 0)],
            prepend: true,
        });
        assert_eq!(state.messages[&1].len(), 2);
        let mut edited = message(2, 1, 0);
        edited.text = "edited".into();
        state.apply(Delta::MessageUpsert(edited));
        assert_eq!(state.messages[&1][1].text, "edited");
    }

    #[test]
    fn failed_send_stays_at_the_bottom_after_a_history_refresh() {
        let mut state = State::new();
        let mut failed = message(-99, 1, 99);
        failed.state = SendState::Failed;
        state.apply(Delta::MessageUpsert(failed.clone()));
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(42, 1, 0)],
            prepend: false,
        });
        assert_eq!(state.messages[&1].last(), Some(&failed));
        state.apply(Delta::MessageUpsert(message(42, 1, 99)));
        assert_eq!(state.messages[&1].len(), 1);
    }

    #[test]
    fn older_pages_stay_in_chronological_order() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(3, 1, 0), message(4, 1, 0)],
            prepend: false,
        });
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(1, 1, 0), message(2, 1, 0), message(3, 1, 0)],
            prepend: true,
        });
        let ids: Vec<_> = state.messages[&1].iter().map(|row| row.id).collect();
        assert_eq!(ids, [1, 2, 3, 4]);
    }

    #[test]
    fn reaction_updates_replace_instead_of_accumulating() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(7, 1, 0)],
            prepend: false,
        });
        let reactions = vec![Reaction {
            emoji: "👍".into(),
            count: 2,
            chosen: false,
        }];

        state.apply(Delta::Reactions {
            chat_id: 1,
            message_id: 7,
            reactions: reactions.clone(),
        });
        state.apply(Delta::Reactions {
            chat_id: 1,
            message_id: 7,
            reactions: reactions.clone(),
        });
        assert_eq!(state.messages[&1][0].reactions, reactions);

        state.apply(Delta::Reactions {
            chat_id: 1,
            message_id: 7,
            reactions: Vec::new(),
        });
        assert_eq!(state.messages[&1][0].reactions.len(), 0);
    }

    #[test]
    fn reaction_snapshot_preserves_chip_order_across_repeats() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(7, 1, 0)],
            prepend: false,
        });
        let reactions = vec![
            Reaction {
                emoji: "❤️".into(),
                count: 3,
                chosen: false,
            },
            Reaction {
                emoji: "🔥".into(),
                count: 1,
                chosen: true,
            },
            Reaction {
                emoji: "👍".into(),
                count: 2,
                chosen: false,
            },
        ];

        state.apply(Delta::Reactions {
            chat_id: 1,
            message_id: 7,
            reactions: reactions.clone(),
        });
        state.apply(Delta::Reactions {
            chat_id: 1,
            message_id: 7,
            reactions: reactions.clone(),
        });

        assert_eq!(state.messages[&1][0].reactions, reactions);
    }

    #[test]
    fn reaction_snapshot_for_missing_message_is_dropped() {
        let mut state = State::new();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: vec![message(7, 1, 0)],
            prepend: false,
        });

        state.apply(Delta::Reactions {
            chat_id: 99,
            message_id: 7,
            reactions: vec![Reaction {
                emoji: "👍".into(),
                count: 1,
                chosen: false,
            }],
        });
        state.apply(Delta::Reactions {
            chat_id: 1,
            message_id: 999,
            reactions: vec![Reaction {
                emoji: "👍".into(),
                count: 1,
                chosen: false,
            }],
        });

        assert!(!state.messages.contains_key(&99));
        assert_eq!(state.messages[&1].len(), 1);
        assert_eq!(state.messages[&1][0].reactions.len(), 0);
    }

    #[test]
    fn a_channel_delete_keeps_the_same_ids_in_other_chats_and_removes_the_whole_batch() {
        let channel = -1_000_000_000_001;
        let other_channel = -1_000_000_000_002;
        let mut state = State::new();
        for chat in [channel, other_channel, 10] {
            state.apply(Delta::Messages {
                chat_id: chat,
                messages: vec![message(42, chat, 0), message(43, chat, 0)],
                prepend: false,
            });
        }
        state.apply(Delta::MessagesRemoved {
            scope: DeleteScope::Chat(channel),
            ids: vec![42, 43],
        });
        assert_eq!(state.messages[&channel].len(), 0);
        assert_eq!(state.messages[&other_channel].len(), 2);
        assert_eq!(state.messages[&10].len(), 2);

        state.apply(Delta::MessagesRemoved {
            scope: DeleteScope::NonChannel,
            ids: vec![42],
        });
        assert_eq!(state.messages[&other_channel].len(), 2);
        assert_eq!(state.messages[&10][0].id, 43);
    }

    #[test]
    fn history_is_bounded_to_the_cap_and_keeps_unsent_rows() {
        let mut state = State::new();
        let pending = message(-1, 1, 77);
        state.apply(Delta::MessageUpsert(pending.clone()));
        let messages: Vec<_> = (1..=i64::try_from(HISTORY_CAP).unwrap() + 5)
            .map(|id| message(id, 1, 0))
            .collect();

        state.apply(Delta::Messages {
            chat_id: 1,
            messages,
            prepend: false,
        });

        let feed = &state.messages[&1];
        assert_eq!(feed.len(), HISTORY_CAP);
        assert_eq!(feed.iter().filter(|row| row.id < 0).count(), 1);
        assert_eq!(feed.first().map(|row| row.id), Some(7));
        assert!(feed.contains(&pending));
    }

    #[test]
    fn prepending_older_history_drops_the_newest_rows() {
        let mut state = State::new();
        let current: Vec<_> = (100..100 + i64::try_from(HISTORY_CAP).unwrap())
            .map(|id| message(id, 1, 0))
            .collect();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: current,
            prepend: false,
        });
        let older: Vec<_> = (1..=10).map(|id| message(id, 1, 0)).collect();

        state.apply(Delta::Messages {
            chat_id: 1,
            messages: older,
            prepend: true,
        });

        let feed = &state.messages[&1];
        assert_eq!(feed.len(), HISTORY_CAP);
        assert_eq!(feed.first().map(|row| row.id), Some(1));
        assert_eq!(feed.last().map(|row| row.id), Some(589));
    }

    #[test]
    fn server_folder_membership_survives_rule_refresh() {
        let mut state = State::new();
        let mut placed = chat(1, 10, false);
        placed.server_folders = vec![0, 1001];
        state.apply(Delta::Chats(vec![placed]));

        // No rule mentions this chat; the positions-derived custom folder
        // must survive the refresh that Delta::Chats triggered.
        assert_eq!(state.chats[0].folders, vec![0, 1001]);

        state.apply(Delta::ChatUpsert(chat(1, 10, false)));
        // A fresh upsert without the membership is replaced wholesale, but
        // assign_folders must not invent or drop custom ids on its own:
        // the row now carries only the base folder until the adapter maps
        // positions again. (Membership retention is exercised above.)
        assert_eq!(state.chats[0].folders, vec![0]);
    }

    #[test]
    fn appended_newer_history_drops_the_oldest_rows() {
        let mut state = State::new();
        let current: Vec<_> = (100..100 + i64::try_from(HISTORY_CAP).unwrap())
            .map(|id| message(id, 1, 0))
            .collect();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: current,
            prepend: false,
        });
        let newer: Vec<_> = (600..610).map(|id| message(id, 1, 0)).collect();

        state.apply(Delta::MessagesAppend {
            chat_id: 1,
            messages: newer,
        });

        let feed = &state.messages[&1];
        assert_eq!(feed.len(), HISTORY_CAP);
        assert_eq!(feed.first().map(|row| row.id), Some(110));
        assert_eq!(feed.last().map(|row| row.id), Some(609));
    }

    #[test]
    fn a_live_upsert_past_the_cap_drops_the_oldest_row() {
        let mut state = State::new();
        let messages: Vec<_> = (1..=i64::try_from(HISTORY_CAP).unwrap())
            .map(|id| message(id, 1, 0))
            .collect();
        state.apply(Delta::Messages {
            chat_id: 1,
            messages,
            prepend: false,
        });

        state.apply(Delta::MessageUpsert(message(
            i64::try_from(HISTORY_CAP).unwrap() + 1,
            1,
            0,
        )));

        let feed = &state.messages[&1];
        assert_eq!(feed.len(), HISTORY_CAP);
        assert_eq!(feed.first().map(|row| row.id), Some(2));
        assert_eq!(
            feed.last().map(|row| row.id),
            Some(i64::try_from(HISTORY_CAP).unwrap() + 1)
        );
    }

    #[test]
    fn an_unread_mark_counts_as_one_in_a_folder_badge() {
        let mut state = State::new();
        let mut row = chat(1, 1, false);
        row.unread_mark = true;
        state.apply(Delta::Chats(vec![row]));
        state.apply(Delta::Folders(vec![Folder {
            id: 2,
            exclude_read: true,
            ..Folder::default()
        }]));

        assert_eq!(state.chats[0].folders, vec![0, 2]);
        assert_eq!(state.folders[0].unread, 1);
    }

    #[test]
    fn signing_out_keeps_appearance_settings() {
        let mut state = State::new();
        state.settings.font_percent = 130;
        state.settings.send_by_enter = false;
        state.apply(Delta::Chats(vec![chat(1, 1, false)]));

        state.apply(Delta::SignedOut);

        assert_eq!(state.chats.len(), 0);
        assert_eq!(state.settings.font_percent, 130);
        assert!(!state.settings.send_by_enter);
    }
}
