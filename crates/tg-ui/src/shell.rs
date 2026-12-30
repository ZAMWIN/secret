//! Iced application: state, update, view, subscription and window settings.
//!
//! This module wires the Tokio worker (ADR 0005) to the shell. It is the only
//! place that owns an action sender; views never touch a channel directly.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc as future_mpsc;
use iced::futures::{SinkExt, Stream};
use iced::widget::text::Wrapping;
use iced::widget::text_editor::{self, Content as TextContent};
use iced::widget::{
    button, center as center_widget, column, container, image, mouse_area, opaque, operation, row,
    scrollable, stack, text, text_input, Column, Space,
};
use iced::{keyboard, time, Color, ContentFit, Element, Fill, Subscription, Task};
use tg_app::delta::{Delta, LoginStep, Status};
use tg_app::layout_config::{LayoutConfig, Side};
use tg_app::mock::MockTg;
use tg_app::model::{Chat, ChatKind, MediaKind, ProxySpecKind};
use tg_app::persist::{self, Preferences};
use tg_app::proxy::ProxyMode;
use tg_app::real::RealTg;
use tg_app::startup::{self, Backend, Mode};
use tg_app::state::State;
use tg_app::{UserAction, Worker};
use tokio::sync::mpsc;

use crate::composer;
use crate::feed;
use crate::graphics;
use crate::message::{ContextTarget, Message, SettingsPage};
use crate::message_menu;
use crate::rail;
use crate::sidebar;
use crate::theme::{ThemeTokens, ThemeTokens as Tokens};

#[derive(Default, PartialEq, Eq)]
enum DemoLaunch {
    #[default]
    Idle,
    Starting,
    Failed,
}

/// Destructive action awaiting modal confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmAction {
    ClearHistory(i64),
    DeleteChat(i64),
    DeleteFolder(i32),
}

/// Folder icon choices for the form: (server icon name, td glyph base).
const FOLDER_ICON_CHOICES: [(&str, &str); 8] = [
    ("All", "folders_folders_all"),
    ("Groups", "folders_folders_group"),
    ("Channels", "folders_folders_channels"),
    ("Bots", "folders_folders_bots"),
    ("Cat", "folders_folders_cat"),
    ("Favorite", "folders_folders_favorite"),
    ("Book", "folders_folders_book"),
    ("Custom", "folders_folders_custom"),
];

/// All application state owned by Iced.
pub struct App {
    /// Immutable snapshot supplied by the worker.
    pub state: State,
    /// Sender created by the worker subscription.
    pub actions: Option<Arc<mpsc::UnboundedSender<UserAction>>>,
    /// Editable layout data.
    pub config: LayoutConfig,
    /// Persisted preferences.
    pub preferences: Preferences,
    feed_revision: u64,
    show_latest: bool,
    window_width: u32,
    window_height: u32,
    sidebar_offset: f32,
    sidebar_height: f32,
    /// Shared login input.
    pub login_value: String,
    login_pending: bool,
    login_error: Option<String>,
    demo: DemoLaunch,
    connection_attempt: u64,
    /// Open context menu target.
    pub menu: Option<ContextTarget>,
    popup: message_menu::Popup,
    pointer: iced::Point,
    pending_delete: Option<(i64, i64)>,
    /// Last visible short status.
    pub notice: String,
    notice_since: Option<Instant>,
    /// Which adapter is active, used by the window title.
    pub mode: Mode,
    /// Proxy route shown on the login screen; cycled by the toggle button.
    proxy_route: tg_app::td_real::ProxyRoute,
    /// Per-chat drafts restored from disk.
    pub drafts: BTreeMap<i64, String>,
    writing_drafts: bool,
    dirty_drafts: bool,
    writing_preferences: bool,
    dirty_preferences: bool,
    closing_window: Option<iced::window::Id>,
    search_timer: Option<iced::task::Handle>,
    last_typing: Option<Instant>,
    /// When the current typing indicator arrived; it expires like tdesktop's.
    typing_since: Option<Instant>,
    /// Local settings panel visibility.
    settings_open: bool,
    /// Current settings modal page (reset to Root on open).
    settings_page: SettingsPage,
    /// Proxy editor shared by sign-in and Settings.
    proxy_host: String,
    proxy_port: String,
    proxy_secret: String,
    proxy_username: String,
    proxy_password: String,
    proxy_kind: ProxySpecKind,
    proxy_edit: Option<(i32, ProxySpecKind)>,
    proxy_keep_auth: bool,
    proxy_error: Option<String>,
    proxy_menu: Option<Option<i32>>,
    proxy_adding: bool,
    proxy_invite: bool,
    /// Title entered in the folder editor.
    folder_form_title: String,
    /// Index into `FOLDER_ICON_CHOICES`.
    folder_form_icon: usize,
    /// Server id being edited; `None` = creating a new folder.
    folder_editing: Option<i32>,
    /// Include/exclude flags (contacts, non-contacts, bots, groups,
    /// channels, exclude muted, exclude read, exclude archived).
    folder_flags: [bool; 8],
    /// Chats ticked as folder pins in the form.
    folder_pinned: Vec<i64>,
    folder_error: Option<String>,
    /// Installed tray icon (Windows, real mode; ADR 0012).
    tray: Option<std::sync::Arc<crate::tray::TrayShared>>,
    window_focused: bool,
    /// Measured `TDLib` files-directory size (bytes), refreshed on open.
    storage_bytes: Option<u64>,
    /// Active composer panel tab; reset to Emoji when the panel closes.
    emoji_tab: composer::EmojiTab,
    /// Main-menu drawer visibility (shell-local).
    drawer_open: bool,
    /// Reaction picker target (chat, message); options live in State.
    reaction_picker: Option<(i64, i64)>,
    poll_selection: Option<(i64, i64, Vec<i32>)>,
    /// Read-only text-selection overlay: (chat, message, editor content).
    text_selection: Option<(i64, i64, TextContent)>,
    /// About/diagnostics panel visibility.
    about_open: bool,
    /// Right-docked profile panel visibility (data in State.profile).
    profile_open: bool,
    profile_fields: Vec<TextContent>,
    /// Pinned bar dismissed for `(chat, message)` until the pin changes.
    pinned_bar_dismissed: Option<(i64, i64)>,
    /// Pending destructive confirmation (clear history / delete chat).
    confirm: Option<ConfirmAction>,
    /// Measured tdlib db/files sizes shown in About (bytes).
    about_db_bytes: Option<u64>,
    about_files_bytes: Option<u64>,
    /// Protocol backend captured at startup (About display only).
    backend: Backend,
    /// Test-DC opt-in captured at startup (About display + db sizing).
    use_test_dc: bool,
    /// Startup choices and the resulting compositor stay fixed while editing preferences.
    launch: graphics::Launch,
    graphics: graphics::Active,
    /// Minimize once after login when `TG_RS_START_MINIMIZED=1` (ADR 0012).
    start_minimized: bool,
    start_minimized_sent: bool,
    /// Oldest message id already requested for the open chat.
    older_request: Option<(i64, i64)>,
    /// Newest message id already requested for the open chat.
    newer_request: Option<(i64, i64)>,
    /// Whether the in-chat search panel is open.
    pub search_open: bool,
    /// `--mock --smoke`: exit on a timer tick after Iced reports its compositor.
    smoke: bool,
    /// Message waiting for destination chats, collected until confirmed.
    forwarding: Option<Forwarding>,
    photo_viewer: Option<PhotoViewer>,
    paste_epoch: u64,
    pasted_photo: Option<PastedPhoto>,
    /// Last opt-in perf snapshot; only used when `TG_RS_PERF=1`.
    last_perf_snapshot: Option<Instant>,
}

/// A message being forwarded: source chat, message id and the target
/// chats toggled in the sidebar until the user confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Forwarding {
    from: i64,
    id: i64,
    targets: Vec<i64>,
}

#[derive(Debug, Clone)]
struct PhotoViewer {
    chat_id: i64,
    message_id: i64,
    preview_image: Option<Arc<tg_app::model::RasterImage>>,
    image: Option<image::Handle>,
    error: Option<String>,
    /// Fit-to-window is 1.0; larger values render into a scrollable.
    zoom: f32,
}

/// Maximum lightbox zoom factor.
const MAX_PHOTO_ZOOM: f32 = 4.0;

fn zoom_in(zoom: f32) -> f32 {
    (zoom * 1.25).min(MAX_PHOTO_ZOOM)
}

fn zoom_out(zoom: f32) -> f32 {
    (zoom / 1.25).max(1.0)
}

fn zoom_percent(zoom: f32) -> u32 {
    (zoom * 100.0).round().max(1.0) as u32
}

/// Start-minimized opt-in: exact `1` after trimming (ADR 0012).
fn start_minimized_from(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim() == "1")
}

/// Git short hash injected at build time by the packaging script
/// (`TG_RS_GIT_HASH`); plain `cargo run` builds report `unknown`.
fn git_hash() -> &'static str {
    option_env!("TG_RS_GIT_HASH").unwrap_or("unknown")
}

impl Default for App {
    fn default() -> Self {
        Self::from_preferences(persist::load_preferences(), graphics::Launch::default())
    }
}

impl App {
    fn from_preferences(preferences: Preferences, launch: graphics::Launch) -> Self {
        let config_path = persist::data_dir().join("config.toml");
        let mut state = State::new();
        state.settings.font_percent = preferences.font_percent;
        state.settings.send_by_enter = preferences.send_by_enter;
        state.settings.show_unread_count = preferences.show_unread_count;
        state.settings.auto_download_media = preferences.auto_download_media;
        state.settings.show_views = preferences.show_views;
        state.settings.show_sender_avatars = preferences.show_sender_avatars;
        state.settings.renderer = preferences.renderer;
        state.settings.graphics_api = preferences.graphics_api;
        state.settings.storage_limit = preferences.storage_limit;
        state.settings.theme = preferences.theme;
        state.settings.show_tray_icon = preferences.show_tray_icon;
        crate::theme::set_active_theme(preferences.theme == persist::ThemePref::Light);
        let args: Vec<String> = std::env::args().collect();
        let mode = if args.iter().any(|arg| arg == "--mock") {
            Mode::Mock
        } else {
            Mode::Real
        };
        let smoke = mode == Mode::Mock && args.iter().any(|arg| arg == "--smoke");
        #[allow(unused_mut)]
        let mut this = Self {
            mode,
            smoke,
            proxy_route: tg_app::td_real::configured_proxy_route(),
            drafts: if mode == Mode::Real && !cfg!(test) {
                persist::load_drafts()
            } else {
                BTreeMap::new()
            },
            writing_drafts: false,
            dirty_drafts: false,
            writing_preferences: false,
            dirty_preferences: false,
            closing_window: None,
            search_timer: None,
            last_typing: None,
            typing_since: None,
            older_request: None,
            newer_request: None,
            search_open: false,
            forwarding: None,
            settings_open: false,
            settings_page: SettingsPage::Root,
            proxy_host: String::new(),
            proxy_port: String::new(),
            proxy_secret: String::new(),
            proxy_username: String::new(),
            proxy_password: String::new(),
            proxy_kind: ProxySpecKind::Mtproto,
            proxy_edit: None,
            proxy_keep_auth: false,
            proxy_error: None,
            proxy_menu: None,
            proxy_adding: false,
            proxy_invite: false,
            folder_form_title: String::new(),
            folder_form_icon: 0,
            folder_editing: None,
            folder_flags: [false; 8],
            folder_pinned: Vec::new(),
            folder_error: None,
            tray: None,
            window_focused: true,
            storage_bytes: None,
            emoji_tab: composer::EmojiTab::Emoji,
            drawer_open: false,
            reaction_picker: None,
            poll_selection: None,
            text_selection: None,
            about_open: false,
            profile_open: false,
            profile_fields: Vec::new(),
            pinned_bar_dismissed: None,
            confirm: None,
            about_db_bytes: None,
            about_files_bytes: None,
            backend: if mode == Mode::Mock {
                Backend::Grammers
            } else {
                startup::backend_from(std::env::var("TG_BACKEND").ok().as_deref())
            },
            use_test_dc: mode != Mode::Mock
                && startup::test_dc_from(std::env::var("TG_TD_USE_TEST_DC").ok().as_deref()),
            launch,
            graphics: graphics::Active::default(),
            start_minimized: start_minimized_from(
                std::env::var("TG_RS_START_MINIMIZED").ok().as_deref(),
            ),
            start_minimized_sent: false,
            photo_viewer: None,
            paste_epoch: 0,
            pasted_photo: None,
            last_perf_snapshot: None,
            state,
            actions: None,
            config: LayoutConfig::load(&config_path),
            feed_revision: 0,
            show_latest: false,
            window_width: preferences.window.width,
            window_height: preferences.window.height,
            sidebar_offset: 0.0,
            sidebar_height: preferences.window.height as f32,
            preferences,
            login_value: String::new(),
            login_pending: false,
            login_error: None,
            demo: DemoLaunch::Idle,
            connection_attempt: 0,
            menu: None,
            popup: message_menu::Popup::default(),
            pointer: iced::Point::ORIGIN,
            pending_delete: None,
            notice: String::new(),
            notice_since: None,
        };
        // Keep the system tray untouched during tests and mock runs.
        #[cfg(not(test))]
        if mode == Mode::Real && this.preferences.show_tray_icon {
            this.tray = crate::tray::install();
        }
        this
    }
}

/// Create the application and ask the worker to bootstrap.
#[must_use]
pub fn new() -> App {
    App::default()
}

struct PastedPhoto {
    chat: i64,
    caption: String,
    photo: tg_app::paste::Photo,
    handle: image::Handle,
}

impl App {
    fn can_paste(&self, chat: i64, epoch: u64) -> bool {
        self.state.selected == Some(chat)
            && self.paste_epoch == epoch
            && self.state.login == LoginStep::LoggedIn
            && self.pasted_photo.is_none()
            && !self.settings_open
            && !self.drawer_open
            && !self.about_open
            && self.photo_viewer.is_none()
            && self.menu.is_none()
            && self.confirm.is_none()
    }

    fn cancel_paste(&mut self) {
        self.paste_epoch = self.paste_epoch.wrapping_add(1);
        self.pasted_photo = None;
    }

    fn emoji_close(&mut self) {
        if self.state.emoji_open {
            send(self, UserAction::CloseEmoji);
            self.state.apply(Delta::EmojiClosed);
        }
        self.emoji_tab = composer::EmojiTab::Emoji;
        self.reaction_picker = None;
        self.text_selection = None;
    }
}

/// Persist the active draft off the UI thread.
fn save_draft(app: &mut App) -> Task<Message> {
    let Some(id) = app.state.selected.filter(|_| app.state.editing.is_none()) else {
        return Task::none();
    };
    if app.state.draft.is_empty() {
        app.drafts.remove(&id);
    } else {
        app.drafts.insert(id, app.state.draft.clone());
    }
    if app.mode == Mode::Mock {
        return Task::none();
    }
    app.dirty_drafts = true;
    write_drafts(app)
}

fn write_drafts(app: &mut App) -> Task<Message> {
    if app.writing_drafts || !app.dirty_drafts {
        return Task::none();
    }
    app.writing_drafts = true;
    app.dirty_drafts = false;
    let drafts = app.drafts.clone();
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || persist::save_drafts(&drafts)).await {
                Ok(result) => result.err().map(|error| error.to_string()),
                Err(error) => Some(error.to_string()),
            }
        },
        Message::DraftSaved,
    )
}

/// Handle one UI message.
pub fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Connection(attempt, message) => {
            if attempt == app.connection_attempt {
                update(app, *message)
            } else {
                Task::none()
            }
        }
        Message::Ready {
            sender,
            authorized,
            queued,
        } => {
            app.actions = Some(sender);
            // Mirror the persisted media preference into the worker.
            send(
                app,
                UserAction::SetAutoDownloadMedia(app.preferences.auto_download_media),
            );
            send(
                app,
                UserAction::SetStorageLimit(app.preferences.storage_limit),
            );
            if authorized {
                send(app, UserAction::Bootstrap);
            } else if app.settings_open && app.settings_page == SettingsPage::Proxy {
                send(app, UserAction::RefreshProxies);
            }
            queued.notify_one();
            let unsent: Vec<_> = app
                .state
                .messages
                .values()
                .flatten()
                .filter(|message| message.id < 0)
                .cloned()
                .collect();
            if !unsent.is_empty() {
                send(app, UserAction::RestoreUnsent(unsent));
            }
            request_visible_sidebar_avatars(app);
            Task::none()
        }
        Message::Delta(Delta::CopyLink(link)) => update(app, Message::Copy(link)),
        Message::Delta(Delta::MenuRights { request, rights }) => {
            if request == app.popup.request
                && matches!(app.menu, Some(ContextTarget::Message { .. }))
            {
                app.popup.failed = rights.is_none();
                app.popup.rights = rights;
            }
            Task::none()
        }
        Message::Delta(Delta::MenuReactions { request, emojis }) => {
            if request == app.popup.request
                && matches!(app.menu, Some(ContextTarget::Message { .. }))
            {
                app.popup.emojis = Some(emojis);
            }
            Task::none()
        }
        Message::Delta(Delta::ProxySettings(settings)) => {
            app.state.apply(Delta::ProxySettings(settings));
            if app.mode == Mode::Real && app.backend == Backend::Tdlib {
                if settings.mode != ProxyMode::Environment {
                    tg_app::td_real::clear_proxy_route_override();
                }
                let saved = if app.use_test_dc {
                    &mut app.preferences.test_proxy
                } else {
                    &mut app.preferences.proxy
                };
                if *saved != settings {
                    *saved = settings;
                    app.dirty_preferences = true;
                    return write_preferences(app);
                }
            }
            Task::none()
        }
        Message::Delta(delta) => {
            if matches!(delta, Delta::PinnedMessage { .. }) {
                app.pinned_bar_dismissed = None;
            }
            let selected = app.state.selected;
            let scroll_target = match &delta {
                Delta::ScrollTo {
                    chat_id,
                    message_id,
                } if Some(*chat_id) == selected => Some((*chat_id, *message_id)),
                _ => None,
            };
            let reset_feed = matches!(&delta, Delta::Selected(id) if *id != selected);
            match &delta {
                Delta::Profile(Some(p)) if app.profile_open && Some(p.chat_id) == selected => {
                    app.profile_fields = [&p.name, &p.username, &p.phone, &p.bio]
                        .into_iter()
                        .map(|s| TextContent::with_text(s))
                        .collect();
                }
                Delta::Selected(_) | Delta::SignedOut | Delta::Profile(None) => {
                    app.profile_fields.clear()
                }
                _ => {}
            }
            if matches!(delta, Delta::Selected(_)) {
                app.cancel_paste();
            }
            if matches!(&delta, Delta::Selected(id) if *id != selected) {
                app.photo_viewer = None;
            }
            match &delta {
                Delta::FullPhotoReady {
                    chat_id,
                    message_id,
                    image,
                } => {
                    if let Some(viewer) = app.photo_viewer.as_mut().filter(|viewer| {
                        viewer.chat_id == *chat_id && viewer.message_id == *message_id
                    }) {
                        viewer.image = Some(crate::avatar::uncached(image));
                        viewer.error = None;
                    }
                }
                Delta::FullPhotoFailed {
                    chat_id,
                    message_id,
                    error,
                } => {
                    if let Some(viewer) = app.photo_viewer.as_mut().filter(|viewer| {
                        viewer.chat_id == *chat_id && viewer.message_id == *message_id
                    }) {
                        viewer.error = Some(error.clone());
                    }
                }
                _ => {}
            }
            let reset_sidebar = matches!(&delta, Delta::ActiveFolder(id) if *id != app.state.active_folder)
                || matches!(&delta, Delta::Query { query, .. } if *query != app.state.query);
            let request_sidebar_avatars = matches!(
                &delta,
                Delta::Chats(_)
                    | Delta::ChatsAppend(_)
                    | Delta::ActiveFolder(_)
                    | Delta::Query { .. }
            );
            let chat_changed = match &delta {
                Delta::MediaLoads { chat_id, .. } => Some(*chat_id) == selected,
                Delta::Messages { chat_id, .. } => Some(*chat_id) == selected,
                Delta::MessagesAppend { chat_id, .. } => Some(*chat_id) == selected,
                Delta::MessageUpsert(message) => Some(message.chat_id) == selected,
                Delta::Reactions { chat_id, .. } => Some(*chat_id) == selected,
                Delta::MessageViews { chat_id, .. } => Some(*chat_id) == selected,
                Delta::AvatarReady {
                    target: tg_app::AvatarTarget::Chat(id),
                    ..
                } => Some(*id) == selected,
                Delta::AvatarReady {
                    target: tg_app::AvatarTarget::Sender(id),
                    ..
                } => {
                    app.state.settings.show_sender_avatars
                        && app
                            .state
                            .open_messages()
                            .iter()
                            .any(|row| row.sender_id == *id)
                }
                Delta::CacheCleared => true,
                Delta::MessagesRemoved { scope, ids } => {
                    selected.is_some_and(|chat| scope.matches(chat))
                        && app
                            .state
                            .open_messages()
                            .iter()
                            .any(|row| ids.contains(&row.id))
                }
                _ => false,
            };
            if chat_changed {
                app.feed_revision = app.feed_revision.wrapping_add(1);
            }
            if let Delta::Toast(text) = &delta {
                app.notice.clone_from(text);
                app.notice_since = Some(Instant::now());
            }
            match &delta {
                Delta::PageLoadFailed { chat_id } => {
                    if app.older_request.map(|(chat, _)| chat) == Some(*chat_id) {
                        app.older_request = None;
                    }
                    if app.newer_request.map(|(chat, _)| chat) == Some(*chat_id) {
                        app.newer_request = None;
                    }
                }
                Delta::SignedOut => {
                    reset_account(app);
                    return update(app, Message::Reconnect);
                }
                Delta::Login(LoginStep::Phone) => reset_account(app),
                Delta::Login(_) | Delta::LoginIdle => {
                    if matches!(delta, Delta::Login(LoginStep::LoggedIn))
                        && app.state.login != LoginStep::LoggedIn
                        && app.settings_open
                    {
                        let _ = update(app, Message::SettingsBack);
                    }
                    app.login_pending = false;
                    app.login_error = None;
                }
                Delta::LoginError(error) => {
                    app.login_pending = false;
                    app.login_error = Some(error.clone());
                }
                _ => {}
            }
            if let Delta::Unread(total) = &delta {
                if *total != app.state.unread_total {
                    crate::taskbar::set_overlay(*total);
                }
            }
            match &delta {
                Delta::Typing(Some(_)) => app.typing_since = Some(Instant::now()),
                Delta::Typing(None) => app.typing_since = None,
                _ => {}
            }
            let minimize_task = if matches!(&delta, Delta::Login(LoginStep::LoggedIn))
                && app.start_minimized
                && !app.start_minimized_sent
            {
                app.start_minimized_sent = true;
                iced::window::oldest().then(|id| match id {
                    Some(id) => iced::window::minimize(id, true),
                    None => Task::none(),
                })
            } else {
                Task::none()
            };
            let qr_poll = matches!(&delta, Delta::Login(LoginStep::QrCode(_)));
            let restore_draft = matches!(&delta, Delta::Selected(_))
                || matches!(&delta, Delta::Editing(None) if app.state.editing.is_some());
            // Tray balloon for incoming messages outside the focused
            // selected chat (ADR 0012; muted chats skipped).
            let balloon = match &delta {
                Delta::MessageUpsert(message)
                    if !message.outgoing
                        && app.tray.is_some()
                        && (!app.window_focused || app.state.selected != Some(message.chat_id))
                        && !app
                            .state
                            .chats
                            .iter()
                            .find(|chat| chat.id == message.chat_id)
                            .is_some_and(|chat| chat.muted) =>
                {
                    let title = app
                        .state
                        .chats
                        .iter()
                        .find(|chat| chat.id == message.chat_id)
                        .map(|chat| chat.title.clone())
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| "Telegram".into());
                    let snippet: String = message
                        .text
                        .chars()
                        .map(|c| if c == '\n' { ' ' } else { c })
                        .take(100)
                        .collect();
                    Some((title, snippet))
                }
                _ => None,
            };
            match &delta {
                Delta::Chats(chats) if !chats.is_empty() => {
                    tg_app::perf::mark_once("first_dialogs");
                }
                Delta::Status(Status::Online) => tg_app::perf::mark_once("status_online"),
                _ => {}
            }
            let picker_changed = matches!(delta, Delta::EmojiToggle)
                || (app.state.emoji_open && matches!(delta, Delta::EmojiClosed));
            let catalogue_changed = matches!(delta, Delta::Stickers(_));
            app.state.apply(delta);
            if picker_changed || reset_feed {
                app.emoji_tab = composer::EmojiTab::Emoji;
            }
            if catalogue_changed
                && app.state.emoji_open
                && app.emoji_tab == composer::EmojiTab::Stickers
            {
                send(app, UserAction::StickerWindow(0));
            }
            if matches!(app.menu, Some(ContextTarget::Message { .. }))
                && !app
                    .state
                    .open_messages()
                    .iter()
                    .any(|m| message_menu::matches(app.menu, m))
            {
                app.menu = None;
                app.pending_delete = None;
            }
            if let (Some(tray), Some((title, snippet))) = (&app.tray, &balloon) {
                tray.show_balloon(title, snippet);
            }
            if qr_poll {
                // QR login advances only when the phone confirms; keep
                // polling the sign-in state until it leaves the QR step.
                send(app, UserAction::LoginQrWait);
            }
            if restore_draft {
                let draft = app
                    .state
                    .selected
                    .and_then(|id| app.drafts.get(&id))
                    .cloned()
                    .unwrap_or_default();
                app.state.apply(Delta::Draft(draft));
            }
            let task = if picker_changed {
                operation::focus(composer::input_id())
            } else if reset_feed {
                app.menu = None;
                app.pending_delete = None;
                app.last_typing = None;
                app.older_request = None;
                app.newer_request = None;
                app.show_latest = false;
                Task::batch([feed::latest(), operation::focus(composer::input_id())])
            } else if reset_sidebar {
                let task = sidebar_top(app);
                if request_sidebar_avatars {
                    request_visible_sidebar_avatars(app);
                }
                task
            } else if let Some((chat, message_id)) = scroll_target {
                feed::scroll_to_message(chat, message_id)
            } else {
                if request_sidebar_avatars {
                    request_visible_sidebar_avatars(app);
                }
                Task::none()
            };
            Task::batch([minimize_task, task])
        }
        Message::PollSelection { chat, id, selected } => {
            if app.state.selected == Some(chat) {
                app.poll_selection = Some((chat, id, selected));
            }
            Task::none()
        }
        Message::Action(action) => {
            if matches!(
                action,
                UserAction::SelectChat(_) | UserAction::Logout | UserAction::BeginEdit { .. }
            ) {
                app.cancel_paste();
            }
            if app.pasted_photo.is_some()
                && matches!(action, UserAction::Send { .. } | UserAction::Edit { .. })
            {
                return Task::none();
            }
            if matches!(action, UserAction::CloseEmoji) {
                app.emoji_close();
                return operation::focus(composer::input_id());
            }
            if matches!(action, UserAction::SendSticker { .. }) && !app.state.emoji_open {
                return Task::none();
            }
            if matches!(
                action,
                UserAction::StickerWindow(_) | UserAction::LoadStickerPreviews
            ) {
                if app.state.emoji_open && app.emoji_tab == composer::EmojiTab::Stickers {
                    send(app, action);
                }
                return Task::none();
            }
            if matches!(action, UserAction::RequestMedia { .. }) {
                send(app, action);
                return Task::none();
            }
            app.proxy_menu = None;
            if matches!(
                action,
                UserAction::SelectChat(_) | UserAction::Vote { .. } | UserAction::Logout
            ) {
                app.poll_selection = None;
            }
            app.notice.clear();
            app.notice_since = None;
            if matches!(
                &action,
                UserAction::SelectChat(_) | UserAction::React { .. }
            ) {
                app.reaction_picker = None;
                app.text_selection = None;
            }
            if let UserAction::OpenProfile(id) = &action {
                if app.state.selected != Some(*id) {
                    return Task::none();
                }
                app.profile_open = true;
                if app
                    .state
                    .saved_messages()
                    .is_some_and(|chat| chat.id == *id)
                {
                    app.menu = None;
                    return Task::none();
                }
                if app.state.selected == Some(*id)
                    && app
                        .state
                        .chats
                        .iter()
                        .any(|chat| chat.id == *id && chat.has_photo && chat.avatar.is_none())
                {
                    send(
                        app,
                        UserAction::RequestAvatars(vec![tg_app::AvatarTarget::Chat(*id)]),
                    );
                }
            }
            if matches!(&action, UserAction::SelectChat(_)) {
                // Profile data is per-chat; switching chats closes the
                // dock instead of showing the previous peer.
                app.profile_open = false;
            }
            if let UserAction::Send { chat, text, .. } = &action {
                if app.state.selected != Some(*chat)
                    || app.state.editing.is_some()
                    || *text != app.state.draft
                    || text.trim().is_empty()
                {
                    return Task::none();
                }
                if !send(app, action) {
                    app.notice = "Not connected — draft kept".into();
                    return Task::none();
                }
                app.state.apply(Delta::Draft(String::new()));
                app.state.apply(Delta::Reply(None));
                // Your own send always lands at the bottom, even when the
                // feed was scrolled up into history.
                app.show_latest = false;
                return Task::batch([
                    save_draft(app),
                    feed::latest(),
                    operation::focus(composer::input_id()),
                ]);
            }
            if let UserAction::InsertEmoji(emoji) = action {
                let mut draft = app.state.draft.clone();
                draft.push_str(&emoji);
                return Task::batch([
                    update(app, Message::ComposerInput(draft)),
                    operation::focus(composer::input_id()),
                ]);
            }
            if let UserAction::Delete { chat, id, .. } = &action {
                if app.pending_delete != Some((*chat, *id)) {
                    return Task::none();
                }
            }
            if let UserAction::SelectChat(to) = &action {
                if let Some(forwarding) = app.forwarding.as_mut() {
                    let to = *to;
                    if to != forwarding.from {
                        match forwarding.targets.iter().position(|target| *target == to) {
                            Some(position) => {
                                forwarding.targets.remove(position);
                            }
                            None => forwarding.targets.push(to),
                        }
                    }
                    return Task::none();
                }
            }
            if matches!(action, UserAction::SelectChat(_)) {
                app.emoji_close();
                app.search_open = false;
                app.photo_viewer = None;
                app.menu = None;
                app.pending_delete = None;
            }
            if app.menu.is_some() || app.pending_delete.is_some() {
                app.menu = None;
                app.pending_delete = None;
            }
            let focus = matches!(
                action,
                UserAction::Reply { .. } | UserAction::BeginEdit { .. }
            );
            send(app, action);
            if focus {
                operation::focus(composer::input_id())
            } else {
                Task::none()
            }
        }
        Message::ComposerPaste(text) => {
            if app.pasted_photo.is_some() {
                return Task::none();
            }
            // Iced reports the entire field after a paste. An image-only paste
            // inserts no characters and can remove the current selection.
            if !empty_insertion(&app.state.draft, &text) {
                return update(app, Message::ComposerInput(text));
            }
            let Some(chat) = app.state.selected else {
                return Task::none();
            };
            if !app.can_paste(chat, app.paste_epoch) {
                return Task::none();
            }
            app.cancel_paste();
            let epoch = app.paste_epoch;
            let replacement = (text != app.state.draft).then_some(text);
            Task::perform(clipboard_paste(replacement), move |result| match result {
                Ok(ClipboardPaste::Text(text)) => Message::ClipboardText { chat, epoch, text },
                Ok(ClipboardPaste::Image(photo)) => Message::ClipboardPhoto {
                    chat,
                    epoch,
                    photo: Ok(photo),
                },
                Err(reason) => Message::ClipboardPhoto {
                    chat,
                    epoch,
                    photo: Err(reason),
                },
            })
        }
        Message::ClipboardText { chat, epoch, text } => {
            if app.can_paste(chat, epoch) {
                return update(app, Message::ComposerInput(text));
            }
            Task::none()
        }
        Message::ClipboardPhoto { chat, epoch, photo } => {
            if !app.can_paste(chat, epoch) || app.state.editing.is_some() {
                return Task::none();
            }
            app.cancel_paste();
            match photo {
                Ok(Some(photo)) => {
                    app.emoji_close();
                    // Keep unconfirmed clipboard pixels out of the long-lived feed cache.
                    let handle = crate::avatar::uncached(&photo.preview);
                    app.pasted_photo = Some(PastedPhoto {
                        chat,
                        caption: String::new(),
                        photo,
                        handle,
                    });
                    return operation::focus(iced::widget::Id::new("photo-caption"));
                }
                Ok(None) => {}
                Err(reason) => {
                    app.notice = reason.into();
                    app.notice_since = Some(Instant::now());
                }
            }
            Task::none()
        }
        Message::PhotoCaption(caption) => {
            if let Some(pending) = &mut app.pasted_photo {
                pending.caption = caption;
            }
            Task::none()
        }
        Message::CancelPaste => {
            app.cancel_paste();
            operation::focus(composer::input_id())
        }
        Message::ConfirmPaste => {
            let Some(pending) = app.pasted_photo.as_ref() else {
                return Task::none();
            };
            let chat = pending.chat;
            if app.state.selected != Some(chat) || app.state.login != LoginStep::LoggedIn {
                return Task::none();
            }
            if !send(
                app,
                UserAction::SendPhoto {
                    chat,
                    photo: pending.photo.clone(),
                    caption: pending.caption.trim().to_owned(),
                },
            ) {
                app.notice = "Not connected — photo kept".into();
                return Task::none();
            }
            app.cancel_paste();
            app.show_latest = false;
            Task::batch([feed::latest(), operation::focus(composer::input_id())])
        }
        Message::ComposerInput(text) => {
            if app.pasted_photo.is_some() {
                return Task::none();
            }
            app.cancel_paste();
            app.state.apply(Delta::Draft(text));
            let task = save_draft(app);
            let now = Instant::now();
            if let Some(chat) = app.state.selected {
                if !app.state.draft.is_empty()
                    && app
                        .last_typing
                        .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(5))
                {
                    app.last_typing = Some(now);
                    send(app, UserAction::SetTyping { chat });
                }
            }
            task
        }
        Message::DraftSaved(error) => {
            app.writing_drafts = false;
            if let Some(error) = error {
                app.notice = format!("Drafts could not be saved: {error}");
                eprintln!("tg-rs: {}", app.notice);
                if !app.dirty_drafts {
                    // A later edit or close request can retry the last snapshot.
                    app.dirty_drafts = true;
                    app.closing_window = None;
                    return Task::none();
                }
            }
            finish_drafts(app)
        }
        Message::CloseRequested(id) => {
            if app.mode == Mode::Mock {
                // The demo never writes drafts or window geometry.
                app.dirty_preferences = false;
                return iced::window::close(id);
            }
            app.closing_window = Some(id);
            app.dirty_preferences = true;
            Task::batch([
                iced::window::position(id).map(Message::WindowPosition),
                finish_drafts(app),
            ])
        }
        Message::WindowPosition(position) => {
            if let Some(point) = position {
                let x = point.x.round() as i32;
                let y = point.y.round() as i32;
                if app.preferences.window.x != x || app.preferences.window.y != y {
                    app.preferences.window.x = x;
                    app.preferences.window.y = y;
                    app.dirty_preferences = true;
                }
            }
            finish_drafts(app)
        }
        Message::PreferencesSaved(error) => {
            app.writing_preferences = false;
            if let Some(error) = error {
                app.notice = format!("Preferences could not be saved: {error}");
                app.notice_since = Some(Instant::now());
                eprintln!("tg-rs: {}", app.notice);
                app.dirty_preferences = false;
            }
            finish_drafts(app)
        }
        Message::SearchInput(query) => {
            let epoch = app.state.search_epoch().wrapping_add(1);
            app.state.apply(Delta::Query {
                query: query.clone(),
                epoch,
            });
            let (task, handle) = Task::perform(
                async { tokio::time::sleep(Duration::from_millis(300)).await },
                move |()| Message::CommitSearch { query, epoch },
            )
            .abortable();
            if let Some(previous) = app.search_timer.replace(handle) {
                previous.abort();
            }
            Task::batch([sidebar_top(app), task])
        }
        Message::CommitSearch { query, epoch } => {
            if query == app.state.query && epoch == app.state.search_epoch() {
                send(app, UserAction::SetQuery { query, epoch });
            }
            Task::none()
        }
        Message::LoginInput(value) => {
            app.login_value = value;
            Task::none()
        }
        Message::LoginSubmit => {
            if app.login_pending || app.actions.is_none() || app.login_value.trim().is_empty() {
                return Task::none();
            }
            let value = app.login_value.clone();
            let action = match app.state.login {
                LoginStep::Phone => UserAction::LoginPhone(value),
                LoginStep::Code { .. } => UserAction::LoginCode(value),
                LoginStep::Password { .. } => UserAction::LoginPassword(value),
                _ => return Task::none(),
            };
            if send(app, action) {
                app.login_value.clear();
                app.login_pending = true;
                app.login_error = None;
            }
            Task::none()
        }
        Message::OpenDemo => {
            if app.mode == Mode::Mock
                || app.state.login == LoginStep::LoggedIn
                || app.demo == DemoLaunch::Starting
            {
                return Task::none();
            }
            app.demo = DemoLaunch::Starting;
            Task::perform(
                async {
                    matches!(
                        tokio::task::spawn_blocking(|| demo_command()?.spawn()).await,
                        Ok(Ok(_))
                    )
                },
                Message::DemoStarted,
            )
        }
        Message::DemoStarted(started) => {
            if !started {
                app.demo = DemoLaunch::Failed;
                return Task::none();
            }
            if app.state.login == LoginStep::LoggedIn {
                app.demo = DemoLaunch::Idle;
                return Task::none();
            }
            iced::window::oldest().then(|window| match window {
                Some(id) => Task::done(Message::CloseRequested(id)),
                None => Task::none(),
            })
        }
        Message::RetryProxyRoute(route) => {
            app.proxy_route = route;
            tg_app::td_real::set_proxy_route_override(route);
            // Preserve the phone number across retries, never a code or password.
            let entered_phone = if app.state.login == LoginStep::Phone {
                std::mem::take(&mut app.login_value)
            } else {
                String::new()
            };
            let reopen = app.actions.is_none()
                && app.settings_open
                && app.settings_page == SettingsPage::Proxy;
            let task = update(app, Message::Reconnect);
            app.login_value = entered_phone;
            if reopen {
                let _ = update(app, Message::OpenSettingsPage(SettingsPage::Proxy));
            }
            task
        }
        Message::Reconnect => {
            if app.state.login != LoginStep::LoggedIn && app.settings_open {
                let _ = update(app, Message::SettingsBack);
            }
            app.connection_attempt = app.connection_attempt.wrapping_add(1);
            app.actions = None;
            app.login_value.clear();
            app.login_pending = false;
            app.login_error = None;
            if app.state.login != LoginStep::LoggedIn {
                app.state.apply(Delta::Login(LoginStep::Phone));
            }
            app.state.apply(Delta::Status(Status::Connecting));
            Task::none()
        }
        Message::Copy(text) => {
            app.menu = None;
            app.pending_delete = None;
            Task::perform(
                async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(mut clipboard) = arboard::Clipboard::new() {
                            let _ = clipboard.set_text(text);
                        }
                    })
                    .await;
                },
                |()| Message::Copied,
            )
        }
        Message::Copied => {
            app.notice = "Copied".into();
            app.notice_since = Some(Instant::now());
            Task::none()
        }
        Message::StartForward { chat, id } => {
            app.menu = None;
            app.pending_delete = None;
            app.forwarding = Some(Forwarding {
                from: chat,
                id,
                targets: Vec::new(),
            });
            app.notice = "Pick one or more chats, then confirm".into();
            app.notice_since = Some(Instant::now());
            Task::none()
        }
        Message::ConfirmForward => {
            if let Some(forwarding) = app.forwarding.take() {
                let mut all_sent = !forwarding.targets.is_empty();
                for to in &forwarding.targets {
                    let sent = send(
                        app,
                        UserAction::Forward {
                            from: forwarding.from,
                            ids: vec![forwarding.id],
                            to: *to,
                        },
                    );
                    all_sent = all_sent && sent;
                }
                app.notice = if forwarding.targets.is_empty() {
                    "No destination picked".into()
                } else if all_sent {
                    format!("Forwarded to {} chats", forwarding.targets.len())
                } else {
                    "Not connected — forward cancelled".into()
                };
                app.notice_since = Some(Instant::now());
            }
            Task::none()
        }
        Message::CancelForward => {
            app.forwarding = None;
            app.notice.clear();
            app.notice_since = None;
            Task::none()
        }
        Message::OpenUrl(crate::message::ProxyInput(url)) => {
            let Some(invite) = crate::proxy_link::parse(&url) else {
                return Task::perform(open_link(url), Message::LinkOpened);
            };
            if app.settings_open || app.state.login != LoginStep::LoggedIn {
                return Task::none();
            }
            if let Ok(spec) = invite {
                let _ = update(app, Message::ProxyAdd);
                app.proxy_kind = spec.kind;
                app.proxy_host = spec.host;
                app.proxy_port = spec.port.to_string();
                app.proxy_username = spec.username;
                app.proxy_password = spec.password;
                app.proxy_secret = spec.secret;
                if build_proxy_spec(app).is_ok() {
                    app.proxy_invite = true;
                    app.settings_page = SettingsPage::Proxy;
                    app.settings_open = true;
                    return Task::none();
                }
                let _ = update(app, Message::ProxyCancel);
            }
            app.notice = "Invalid Telegram proxy link".into();
            app.notice_since = Some(Instant::now());
            Task::none()
        }
        Message::OpenPath(path) => Task::perform(open_media_path(path), Message::LinkOpened),
        Message::PickFile => {
            app.emoji_close();
            match app.state.selected {
                Some(chat) => Task::perform(pick_file(), move |path| match path {
                    Some(path) => Message::Action(UserAction::Attach { chat, path }),
                    None => Message::FilePicked(None),
                }),
                None => Task::none(),
            }
        }
        Message::FilePicked(_) => Task::none(),
        Message::LinkOpened(error) => {
            if let Some(error) = error {
                app.notice = format!("Could not open the link: {error}");
                app.notice_since = Some(Instant::now());
                eprintln!("tg-rs: {}", app.notice);
            }
            Task::none()
        }
        Message::KeyEvent(event) => key_event(app, event),
        Message::MenuPointer(point) => {
            app.pointer = point;
            Task::none()
        }
        Message::ExpandReactions => {
            app.popup.expanded = true;
            Task::none()
        }
        Message::OpenMenu(target) => {
            let request = app.popup.request.wrapping_add(1);
            app.popup = message_menu::Popup {
                request,
                anchor: app.pointer,
                ..Default::default()
            };
            if let ContextTarget::Message { chat, id } = target {
                if app.state.selected != Some(chat) {
                    return Task::none();
                }
                if id > 0
                    && app.state.open_messages().iter().any(|m| {
                        m.id == id
                            && matches!(
                                m.state,
                                tg_app::model::SendState::Sent | tg_app::model::SendState::Read
                            )
                    })
                {
                    app.popup.failed = !send(app, UserAction::RequestMenu { chat, id, request });
                }
            }
            app.pending_delete = None;
            // Panels are mutually exclusive: opening a menu closes the
            // drawer/settings/about stack instead of painting over it.
            app.drawer_open = false;
            app.settings_open = false;
            app.about_open = false;
            app.emoji_close();
            app.menu = Some(target);
            Task::none()
        }
        Message::ConfirmDelete { chat, id } => {
            if app.menu == Some(ContextTarget::Message { chat, id })
                && app.state.selected == Some(chat)
            {
                app.pending_delete = Some((chat, id));
            }
            Task::none()
        }
        Message::CloseMenu => {
            app.menu = None;
            app.pending_delete = None;
            Task::none()
        }
        Message::CloseProfile => {
            app.profile_open = false;
            app.profile_fields.clear();
            send(app, UserAction::CloseProfile);
            Task::none()
        }
        Message::ProfileSelect(chat, index, action) => {
            if app.profile_open && app.state.selected == Some(chat) {
                if let Some(field) = app.profile_fields.get_mut(index) {
                    apply_readonly_action(field, action);
                }
            }
            Task::none()
        }
        Message::WindowFocus(focused) => {
            app.window_focused = focused;
            if !focused {
                app.menu = None;
                app.pending_delete = None;
            }
            Task::none()
        }
        Message::WindowOpened => {
            tg_app::perf::mark_once("window_opened");
            iced::system::information().map(|info| Message::GraphicsInfo {
                backend: info.graphics_backend,
                adapter: info.graphics_adapter,
            })
        }
        Message::GraphicsInfo { backend, adapter } => {
            app.graphics = graphics::Active { backend, adapter };
            eprintln!("renderer active: {}", app.graphics.renderer());
            if let Some(reason) = app.launch.fallback(&app.graphics.backend) {
                eprintln!("{reason}");
                if app.notice.is_empty() {
                    app.notice = reason.into();
                    app.notice_since = Some(Instant::now());
                }
            }
            Task::none()
        }
        Message::TrayClicked => iced::window::oldest().then(|id| match id {
            Some(id) => iced::window::minimize(id, false),
            None => Task::none(),
        }),
        Message::DismissPinnedBar => {
            if let (Some(chat), Some(message)) = (app.state.pinned_chat, &app.state.pinned_message)
            {
                app.pinned_bar_dismissed = Some((chat, message.id));
            }
            Task::none()
        }
        Message::ConfirmClearHistory { chat } => {
            app.confirm = Some(ConfirmAction::ClearHistory(chat));
            app.menu = None;
            Task::none()
        }
        Message::ConfirmDeleteChat { chat } => {
            app.confirm = Some(ConfirmAction::DeleteChat(chat));
            app.menu = None;
            Task::none()
        }
        Message::ConfirmYes => {
            match app.confirm.take() {
                Some(ConfirmAction::ClearHistory(chat)) => {
                    send(app, UserAction::ClearHistory { chat });
                }
                Some(ConfirmAction::DeleteChat(chat)) => {
                    send(app, UserAction::DeleteChat { chat });
                }
                Some(ConfirmAction::DeleteFolder(server_id)) => {
                    send(app, UserAction::DeleteFolder { server_id });
                }
                None => {}
            }
            Task::none()
        }
        Message::ConfirmNo => {
            app.confirm = None;
            Task::none()
        }
        Message::OpenPhoto { chat, id } => {
            let Some(message) = app
                .state
                .messages
                .get(&chat)
                .and_then(|feed| feed.iter().find(|message| message.id == id))
                .filter(|message| message.media == Some(MediaKind::Photo))
            else {
                return Task::none();
            };
            app.photo_viewer = Some(PhotoViewer {
                chat_id: chat,
                message_id: id,
                preview_image: message.media_image.clone(),
                image: None,
                error: None,
                zoom: 1.0,
            });
            send(
                app,
                UserAction::RequestFullPhoto {
                    chat,
                    message_id: id,
                },
            );
            Task::none()
        }
        Message::ClosePhoto => {
            app.photo_viewer = None;
            Task::none()
        }
        Message::PhotoZoomIn => {
            if let Some(viewer) = app.photo_viewer.as_mut() {
                viewer.zoom = zoom_in(viewer.zoom);
            }
            Task::none()
        }
        Message::PhotoZoomOut => {
            if let Some(viewer) = app.photo_viewer.as_mut() {
                viewer.zoom = zoom_out(viewer.zoom);
            }
            Task::none()
        }
        Message::PhotoZoomReset => {
            if let Some(viewer) = app.photo_viewer.as_mut() {
                viewer.zoom = 1.0;
            }
            Task::none()
        }
        Message::ToggleSearch => {
            app.search_open = !app.search_open;
            app.emoji_close();
            if app.search_open {
                operation::focus(search_input_id())
            } else {
                Task::none()
            }
        }
        Message::ToggleDrawer => {
            app.drawer_open = !app.drawer_open;
            if app.drawer_open {
                app.settings_open = false;
                app.about_open = false;
                app.menu = None;
                app.emoji_close();
            }
            Task::none()
        }
        Message::DrawerAction(action) => {
            app.drawer_open = false;
            if matches!(action, UserAction::SelectChat(_)) {
                return update(app, Message::Action(action));
            }
            send(app, action);
            Task::none()
        }
        Message::OpenReactionPicker { chat, id } => {
            app.reaction_picker = Some((chat, id));
            app.menu = None;
            app.drawer_open = false;
            app.settings_open = false;
            app.about_open = false;
            send(app, UserAction::RequestAvailableReactions { chat, id });
            Task::none()
        }
        Message::CloseReactionPicker => {
            app.reaction_picker = None;
            Task::none()
        }
        Message::OpenTextSelection { chat, id, text } => {
            app.text_selection = Some((chat, id, TextContent::with_text(&text)));
            app.menu = None;
            app.drawer_open = false;
            app.settings_open = false;
            app.about_open = false;
            Task::none()
        }
        Message::TextSelectionAction(action) => {
            if let Some((_, _, content)) = &mut app.text_selection {
                apply_readonly_action(content, action);
            }
            Task::none()
        }
        Message::CloseTextSelection => {
            app.text_selection = None;
            Task::none()
        }
        Message::ToggleAbout => {
            app.drawer_open = false;
            app.about_open = !app.about_open;
            if app.about_open {
                app.settings_open = false;
                app.menu = None;
                app.emoji_close();
                let base = startup::tdlib_leaf_dir(&persist::data_dir(), app.use_test_dc);
                let db_dir = base.join("db");
                let files_dir = base.join("files");
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            (
                                measure_files_bytes(&db_dir),
                                measure_files_bytes(&files_dir),
                            )
                        })
                        .await
                        .unwrap_or_default()
                    },
                    |(db, files)| Message::AboutSizes { db, files },
                )
            } else {
                Task::none()
            }
        }
        Message::AboutSizes { db, files } => {
            app.about_db_bytes = Some(db);
            app.about_files_bytes = Some(files);
            Task::none()
        }
        Message::ToggleSettings => {
            if app.proxy_invite {
                return update(app, Message::ProxyCancel);
            }
            app.drawer_open = false;
            app.about_open = false;
            app.menu = None;
            app.settings_open = !app.settings_open;
            app.emoji_close();
            if app.settings_open {
                app.settings_page = SettingsPage::Root;
                let files_dir =
                    startup::tdlib_leaf_dir(&tg_app::persist::data_dir(), app.use_test_dc)
                        .join("files");
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || measure_files_bytes(&files_dir))
                            .await
                            .unwrap_or_default()
                    },
                    Message::StorageSize,
                )
            } else {
                Task::none()
            }
        }
        Message::StorageSize(bytes) => {
            app.storage_bytes = Some(bytes);
            Task::none()
        }
        Message::OpenSettingsPage(page) => {
            app.proxy_menu = None;
            app.settings_page = page;
            if page == SettingsPage::Proxy {
                app.settings_open = true;
                send(app, UserAction::RefreshProxies);
            }
            Task::none()
        }
        Message::ToggleTheme => {
            let theme = match app.preferences.theme {
                persist::ThemePref::Dark => persist::ThemePref::Light,
                persist::ThemePref::Light => persist::ThemePref::Dark,
            };
            app.preferences.theme = theme;
            app.state.settings.theme = theme;
            app.dirty_preferences = true;
            crate::theme::set_active_theme(theme == persist::ThemePref::Light);
            // Refresh the cached feed window with the new palette.
            app.feed_revision = app.feed_revision.wrapping_add(1);
            Task::none()
        }
        Message::ToggleTrayIcon if !cfg!(windows) => Task::none(),
        Message::ToggleTrayIcon => {
            let on = !app.preferences.show_tray_icon;
            app.preferences.show_tray_icon = on;
            app.state.settings.show_tray_icon = on;
            app.dirty_preferences = true;
            #[cfg(not(test))]
            if on {
                if app.tray.is_none() && app.mode == Mode::Real {
                    app.tray = crate::tray::install();
                }
            } else {
                app.tray = None;
            }
            Task::none()
        }
        Message::ProfileMessage => {
            let _ = update(app, Message::CloseProfile);
            operation::focus(composer::input_id())
        }
        Message::SettingsBack => {
            if app.settings_page == SettingsPage::Proxy {
                app.proxy_menu = None;
                let _ = update(app, Message::ProxyCancel);
                if app.state.login != LoginStep::LoggedIn {
                    app.settings_open = false;
                }
            }
            app.settings_page = SettingsPage::Root;
            Task::none()
        }
        Message::ProxyMenu(id) => {
            app.proxy_menu = (app.proxy_menu != Some(id)).then_some(id);
            Task::none()
        }
        Message::ProxyAdd => {
            let _ = update(app, Message::ProxyCancel);
            app.proxy_menu = None;
            app.proxy_adding = true;
            Task::none()
        }
        Message::ProxyEdit(id) => {
            let _ = update(app, Message::ProxyCancel);
            app.proxy_menu = None;
            if let Some(p) = app.state.proxies.iter().find(|p| p.id == id) {
                app.proxy_kind = match p.kind.as_str() {
                    "MTProto" => ProxySpecKind::Mtproto,
                    "HTTP" => ProxySpecKind::Http,
                    "SOCKS5" => ProxySpecKind::Socks5,
                    _ => return Task::none(),
                };
                app.proxy_edit = Some((id, app.proxy_kind));
                app.proxy_host.clone_from(&p.host);
                app.proxy_port = p.port.to_string();
                app.proxy_adding = true;
                app.proxy_keep_auth = true;
            }
            Task::none()
        }
        Message::ProxyKeepAuth => {
            app.proxy_keep_auth = !app.proxy_keep_auth;
            app.proxy_error = None;
            Task::none()
        }
        Message::ProxyCancel => {
            if app.proxy_invite {
                app.settings_open = false;
                app.settings_page = SettingsPage::Root;
                app.proxy_invite = false;
            }
            app.proxy_adding = false;
            app.proxy_error = None;
            app.proxy_host.clear();
            app.proxy_port.clear();
            app.proxy_username.clear();
            app.proxy_password.clear();
            app.proxy_secret.clear();
            app.proxy_kind = ProxySpecKind::Mtproto;
            app.proxy_edit = None;
            app.proxy_keep_auth = false;
            Task::none()
        }
        Message::ProxyFormEdited { field, value } => {
            let value = value.0;
            match field {
                0 => app.proxy_host = value,
                1 => app.proxy_port = value,
                2 => app.proxy_secret = value,
                3 => app.proxy_username = value,
                _ => app.proxy_password = value,
            }
            app.proxy_error = None;
            Task::none()
        }
        Message::ProxyKind(kind) => {
            app.proxy_kind = kind;
            app.proxy_keep_auth = app.proxy_edit.is_some_and(|(_, original)| original == kind);
            app.proxy_username.clear();
            app.proxy_password.clear();
            app.proxy_secret.clear();
            app.proxy_error = None;
            Task::none()
        }
        Message::FoldersNew | Message::FolderFormCancel => {
            reset_folder_form(app);
            Task::none()
        }
        Message::FoldersEdit { folder_id } => {
            if let Some(folder) = app.state.folders.iter().find(|f| f.id == folder_id) {
                let Some(id) = folder_server_id(folder_id) else {
                    return Task::none();
                };
                app.folder_editing = Some(id);
                app.folder_form_title = folder.title.clone();
                app.folder_form_icon = FOLDER_ICON_CHOICES
                    .iter()
                    .position(|(_, td)| *td == folder.icon)
                    .unwrap_or(0);
                app.folder_flags = [
                    folder.contacts,
                    folder.non_contacts,
                    folder.bots,
                    folder.groups,
                    folder.broadcasts,
                    folder.exclude_muted,
                    folder.exclude_read,
                    folder.exclude_archived,
                ];
                app.folder_pinned = folder.include_peers.clone();
                app.folder_error = None;
            }
            Task::none()
        }
        Message::FolderTitleEdited(value) => {
            app.folder_form_title = value;
            app.folder_error = None;
            Task::none()
        }
        Message::FolderIconCycle { dir } => {
            let len = FOLDER_ICON_CHOICES.len();
            let next = app.folder_form_icon % len + len;
            app.folder_form_icon = next.saturating_add_signed(isize::from(dir)) % len;
            Task::none()
        }
        Message::FolderBoolToggle(index) => {
            if let Some(flag) = app.folder_flags.get_mut(index) {
                *flag = !*flag;
            }
            Task::none()
        }
        Message::FolderPinToggle(chat_id) => {
            if let Some(pos) = app.folder_pinned.iter().position(|id| *id == chat_id) {
                app.folder_pinned.remove(pos);
            } else {
                app.folder_pinned.push(chat_id);
            }
            Task::none()
        }
        Message::FolderMove { folder_id, dir } => {
            let mut custom: Vec<i64> = app
                .state
                .folders
                .iter()
                .filter(|folder| folder.id >= 1000)
                .map(|folder| folder.id)
                .collect();
            if let Some(pos) = custom.iter().position(|id| *id == folder_id) {
                if let Some(target) = pos
                    .checked_add_signed(isize::from(dir))
                    .filter(|&n| n < custom.len())
                {
                    custom.swap(pos, target);
                    let Some(server_ids) = custom.into_iter().map(folder_server_id).collect()
                    else {
                        return Task::none();
                    };
                    send(app, UserAction::ReorderFolders { server_ids });
                }
            }
            Task::none()
        }
        Message::FolderSave => {
            match build_folder_spec(app) {
                Ok(spec) => {
                    let editing = app.folder_editing;
                    reset_folder_form(app);
                    match editing {
                        Some(server_id) => {
                            send(app, UserAction::EditFolder { server_id, spec });
                        }
                        None => {
                            send(app, UserAction::CreateFolder { spec });
                        }
                    }
                }
                Err(error) => app.folder_error = Some(error),
            }
            Task::none()
        }
        Message::ConfirmDeleteFolder { server_id } => {
            app.confirm = Some(ConfirmAction::DeleteFolder(server_id));
            app.menu = None;
            Task::none()
        }
        Message::ProxyAddSubmit => {
            if !app.proxy_adding || !app.settings_open || app.settings_page != SettingsPage::Proxy {
                return Task::none();
            }
            match build_proxy_spec(app) {
                Ok(spec) => {
                    let action = match app.proxy_edit {
                        Some((id, _)) => UserAction::EditProxy {
                            id,
                            spec,
                            keep_auth: app.proxy_keep_auth,
                        },
                        None => UserAction::AddProxy { spec },
                    };
                    if send(app, action) {
                        return update(app, Message::ProxyCancel);
                    }
                    app.proxy_error = Some("Not connected".into());
                }
                Err(error) => app.proxy_error = Some(error),
            }
            Task::none()
        }
        Message::PickerScrollEnd => Task::none(),
        Message::SelectEmojiTab(tab) => {
            if tab == app.emoji_tab {
                return Task::none();
            }
            if app.emoji_tab == composer::EmojiTab::Stickers {
                send(app, UserAction::LeaveStickers);
            }
            app.emoji_tab = tab;
            if tab == composer::EmojiTab::Stickers && app.state.emoji_open {
                send(app, UserAction::StickerWindow(0));
            }
            operation::focus(composer::input_id())
        }
        Message::EditFolders => {
            // Rail Edit opens the Settings modal on the Folders page
            // (tdesktop folder settings live there too).
            app.drawer_open = false;
            app.about_open = false;
            app.menu = None;
            app.emoji_close();
            app.settings_open = true;
            app.settings_page = SettingsPage::Folders;
            Task::none()
        }
        Message::CycleStorageLimit => {
            let next = app.preferences.storage_limit.next();
            app.preferences.storage_limit = next;
            app.state.settings.storage_limit = next;
            app.dirty_preferences = true;
            send(app, UserAction::SetStorageLimit(next));
            write_preferences(app)
        }
        Message::SetFontPercent(percent) => {
            let percent = percent.clamp(80, 150);
            app.preferences.font_percent = percent;
            app.state.settings.font_percent = percent;
            app.dirty_preferences = true;
            write_preferences(app)
        }
        Message::ToggleSendByEnter => {
            let enabled = !app.preferences.send_by_enter;
            app.preferences.send_by_enter = enabled;
            app.state.settings.send_by_enter = enabled;
            app.dirty_preferences = true;
            write_preferences(app)
        }
        Message::ToggleUnreadCount => {
            let enabled = !app.preferences.show_unread_count;
            app.preferences.show_unread_count = enabled;
            app.state.settings.show_unread_count = enabled;
            app.dirty_preferences = true;
            write_preferences(app)
        }
        Message::ToggleAutoDownloadMedia => {
            let enabled = !app.preferences.auto_download_media;
            app.preferences.auto_download_media = enabled;
            app.state.settings.auto_download_media = enabled;
            app.dirty_preferences = true;
            send(app, UserAction::SetAutoDownloadMedia(enabled));
            write_preferences(app)
        }
        Message::ToggleShowViews => {
            let enabled = !app.preferences.show_views;
            app.preferences.show_views = enabled;
            app.state.settings.show_views = enabled;
            app.dirty_preferences = true;
            write_preferences(app)
        }
        Message::SetRenderer(next) => {
            app.preferences.renderer = next;
            app.state.settings.renderer = next;
            app.dirty_preferences = true;
            write_preferences(app)
        }
        Message::SetGraphicsApi(api) => {
            if app.preferences.renderer != persist::RendererPref::Wgpu
                || !graphics::apis(cfg!(windows)).contains(&api)
            {
                return Task::none();
            }
            app.preferences.graphics_api = api;
            app.state.settings.graphics_api = api;
            app.dirty_preferences = true;
            write_preferences(app)
        }
        Message::ToggleSenderAvatars => {
            let enabled = !app.preferences.show_sender_avatars;
            app.preferences.show_sender_avatars = enabled;
            app.state.settings.show_sender_avatars = enabled;
            app.dirty_preferences = true;
            write_preferences(app)
        }
        Message::OpenSearchHit { chat, id } => {
            app.search_open = false;
            app.profile_open = false;
            send(app, UserAction::SelectChat(chat));
            if let Some(id) = id {
                send(app, UserAction::JumpTo { chat, id });
            }
            Task::none()
        }
        Message::ScrollBottom => {
            app.show_latest = false;
            if let Some(chat) = app.state.selected {
                request_newer(app, chat);
            }
            feed::latest()
        }
        Message::FeedScrolled {
            chat: Some(chat),
            message_ids,
            avatar_targets,
            at_top,
            at_bottom,
        } => {
            // One scrollable serves every chat; a queued event captured for
            // the previously open chat must not act on the current one.
            if app.state.selected != Some(chat) {
                return Task::none();
            }
            app.show_latest = !at_bottom;
            if !message_ids.is_empty() {
                send(app, UserAction::RequestMedia { chat, message_ids });
            }
            if !avatar_targets.is_empty() {
                send(app, UserAction::RequestAvatars(avatar_targets));
            }
            if at_top {
                request_older(app, chat);
            }
            if at_bottom {
                request_newer(app, chat);
            }
            Task::none()
        }
        Message::FeedScrolled { .. } => Task::none(),
        Message::SidebarScrolled { offset, height } => {
            app.sidebar_offset = offset;
            app.sidebar_height = height;
            request_visible_sidebar_avatars(app);
            Task::none()
        }
        Message::Resized(size) => {
            let width = size.width.max(1.0) as u32;
            let height = size.height.max(1.0) as u32;
            app.window_width = width;
            app.window_height = height;
            app.sidebar_height = size.height;
            if app.preferences.window.width != width || app.preferences.window.height != height {
                app.preferences.window.width = width;
                app.preferences.window.height = height;
                app.dirty_preferences = true;
            }
            Task::none()
        }
        Message::Tick => {
            if app
                .notice_since
                .is_some_and(|since| since.elapsed() >= Duration::from_secs(5))
            {
                app.notice.clear();
                app.notice_since = None;
            }
            if typing_expired(app.typing_since, Instant::now()) {
                app.typing_since = None;
                app.state.apply(Delta::Typing(None));
            }
            maybe_log_perf_snapshot(app);
            write_preferences(app)
        }
        Message::SmokeElapsed => {
            // A slow GPU can still be opening the window at the first tick.
            if app.smoke && !app.graphics.backend.is_empty() {
                iced::exit()
            } else {
                Task::none()
            }
        }
    }
}

/// How long a typing indicator stays visible, as in tdesktop.
const TYPING_TIMEOUT: Duration = Duration::from_secs(6);

/// Whether a typing indicator that started at `since` has expired by `now`.
fn typing_expired(since: Option<Instant>, now: Instant) -> bool {
    since.is_some_and(|since| now.duration_since(since) >= TYPING_TIMEOUT)
}

/// Opt-in memory counters, mirroring `tg_core::perf`: read once, exact `1`.
static PERF_SNAPSHOT_ENABLED: OnceLock<bool> = OnceLock::new();

fn perf_snapshot_enabled() -> bool {
    *PERF_SNAPSHOT_ENABLED
        .get_or_init(|| perf_enabled_value(std::env::var_os("TG_RS_PERF").as_deref()))
}

fn perf_enabled_value(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new("1"))
}

/// Minimum gap between `perf_snapshot` log lines on the 5 s tick.
const PERF_SNAPSHOT_INTERVAL: Duration = Duration::from_secs(30);

fn perf_snapshot_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.duration_since(last) >= PERF_SNAPSHOT_INTERVAL)
}

/// Counts and byte totals collected for one snapshot. No content, names,
/// paths or ids are ever logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PerfSnapshot {
    dialogs: usize,
    history_rows: usize,
    open_rows: usize,
    sender_avatar_entries: usize,
    sender_avatar_bytes: usize,
    chat_avatar_entries: usize,
    chat_avatar_bytes: usize,
    stickers: usize,
    width_cache_entries: usize,
}

fn perf_snapshot(state: &State) -> PerfSnapshot {
    let (chat_avatar_entries, chat_avatar_bytes) = state
        .chats
        .iter()
        .filter_map(|chat| chat.avatar.as_deref())
        .fold((0usize, 0usize), |(count, bytes), image| {
            (count + 1, bytes + image.rgba.len())
        });
    PerfSnapshot {
        dialogs: state.chats.len(),
        history_rows: state.messages.values().map(Vec::len).sum(),
        open_rows: state.open_messages().len(),
        sender_avatar_entries: state.sender_avatars.len(),
        sender_avatar_bytes: state
            .sender_avatars
            .values()
            .map(|image| image.rgba.len())
            .sum(),
        chat_avatar_entries,
        chat_avatar_bytes,
        stickers: state.stickers.len(),
        width_cache_entries: feed::width_cache_len(),
    }
}

/// Log one `perf_snapshot` line at most every [`PERF_SNAPSHOT_INTERVAL`],
/// called from the existing periodic tick. No-op unless `TG_RS_PERF=1`.
/// In-flight download counts are not reachable from the shell `State`, so
/// they are deliberately not reported here rather than approximated.
fn maybe_log_perf_snapshot(app: &mut App) {
    if !perf_snapshot_enabled() {
        return;
    }
    let now = Instant::now();
    if !perf_snapshot_due(app.last_perf_snapshot, now) {
        return;
    }
    app.last_perf_snapshot = Some(now);
    let snapshot = perf_snapshot(&app.state);
    // tg-ui has no `tracing` dependency (only `tracing-subscriber`), so this
    // uses the shell's existing `eprintln!` pattern with the same stable
    // prefix and field names a `tracing::info!` line would carry.
    eprintln!(
        "perf_snapshot dialogs={} history_rows={} open_rows={} \
         sender_avatar_entries={} sender_avatar_bytes={} \
         chat_avatar_entries={} chat_avatar_bytes={} stickers={} \
         width_cache_entries={}",
        snapshot.dialogs,
        snapshot.history_rows,
        snapshot.open_rows,
        snapshot.sender_avatar_entries,
        snapshot.sender_avatar_bytes,
        snapshot.chat_avatar_entries,
        snapshot.chat_avatar_bytes,
        snapshot.stickers,
        snapshot.width_cache_entries,
    );
}

fn finish_drafts(app: &mut App) -> Task<Message> {
    if !app.writing_drafts
        && !app.dirty_drafts
        && !app.writing_preferences
        && !app.dirty_preferences
    {
        if let Some(id) = app.closing_window.take() {
            app.tray = None;
            return iced::window::close(id);
        }
    }
    Task::batch([write_drafts(app), write_preferences(app)])
}

fn empty_insertion(before: &str, after: &str) -> bool {
    if after.len() > before.len() {
        return false;
    }
    let common = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    before.as_bytes().ends_with(&after.as_bytes()[common..])
}

enum ClipboardPaste {
    Text(String),
    Image(Option<tg_app::paste::Photo>),
}

async fn clipboard_paste(replacement: Option<String>) -> Result<ClipboardPaste, &'static str> {
    tokio::task::spawn_blocking(move || {
        let mut clipboard = arboard::Clipboard::new().map_err(|_| "Clipboard unavailable")?;
        // Replacing a selection with a shorter substring can look like a deletion.
        // Only use the edited field from Iced, never insert text from a later read.
        if let Some(text) = replacement {
            if clipboard
                .get_text()
                .is_ok_and(|s| s.chars().any(|c| !c.is_control()))
            {
                return Ok(ClipboardPaste::Text(text));
            }
        }
        let image = match clipboard.get_image() {
            Ok(image) => image,
            Err(arboard::Error::ContentNotAvailable) => return Ok(ClipboardPaste::Image(None)),
            Err(_) => return Err("Could not read the clipboard image"),
        };
        drop(clipboard);
        tg_app::paste::Photo::from_rgba(image.width, image.height, image.bytes.into_owned())
            .map(|photo| ClipboardPaste::Image(Some(photo)))
            .map_err(|_| "Unsupported image size or format")
    })
    .await
    .map_err(|_| "Could not prepare the photo")?
}

async fn pick_file() -> Option<std::path::PathBuf> {
    tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("Attach a file")
            .pick_file()
    })
    .await
    .ok()
    .flatten()
}

async fn open_link(url: String) -> Option<String> {
    match tokio::task::spawn_blocking(move || crate::links::open(&url)).await {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(error) => Some(error.to_string()),
    }
}

async fn open_media_path(path: std::path::PathBuf) -> Option<String> {
    match tokio::task::spawn_blocking(move || crate::links::open_path(&path)).await {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(error) => Some(error.to_string()),
    }
}

fn write_preferences(app: &mut App) -> Task<Message> {
    if app.writing_preferences || !app.dirty_preferences {
        return Task::none();
    }
    app.writing_preferences = true;
    app.dirty_preferences = false;
    if app.mode == Mode::Mock || cfg!(test) {
        app.writing_preferences = false;
        return Task::none();
    }
    let preferences = app.preferences.clone();
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || persist::save_preferences(&preferences)).await
            {
                Ok(result) => result.err().map(|error| error.to_string()),
                Err(error) => Some(error.to_string()),
            }
        },
        Message::PreferencesSaved,
    )
}

fn reset_account(app: &mut App) {
    app.profile_open = false;
    app.profile_fields.clear();
    app.cancel_paste();
    let _ = update(app, Message::ProxyCancel);
    app.proxy_menu = None;
    if app.state.unread_total != 0 {
        crate::taskbar::set_overlay(0);
    }
    app.state.apply(Delta::SignedOut);
    app.login_pending = false;
    app.login_error = None;
    app.menu = None;
    app.pending_delete = None;
    app.notice.clear();
    app.notice_since = None;
    app.search_open = false;
    app.photo_viewer = None;
    app.sidebar_offset = 0.0;
}

/// Ask for the previous page once per oldest message so scrolling cannot spam.
fn request_older(app: &mut App, chat: i64) {
    let Some(oldest) = app
        .state
        .messages
        .get(&chat)
        .and_then(|feed| feed.first())
        .map(|message| message.id)
    else {
        return;
    };
    if oldest <= 0 || app.older_request == Some((chat, oldest)) {
        return;
    }
    app.older_request = Some((chat, oldest));
    send(app, UserAction::LoadOlder(chat));
}

/// Ask for the newest tail once per newest message so scrolling cannot spam.
fn request_newer(app: &mut App, chat: i64) {
    let Some(newest) = app
        .state
        .messages
        .get(&chat)
        .and_then(|feed| feed.iter().rfind(|row| row.id > 0))
        .map(|message| message.id)
    else {
        return;
    };
    if app.newer_request == Some((chat, newest)) {
        return;
    }
    app.newer_request = Some((chat, newest));
    send(app, UserAction::LoadNewer(chat));
}

fn send(app: &App, action: UserAction) -> bool {
    app.actions
        .as_ref()
        .is_some_and(|sender| sender.send(action).is_ok())
}

fn request_visible_sidebar_avatars(app: &App) {
    let targets =
        sidebar::visible_avatar_requests(&app.state, app.sidebar_offset, app.sidebar_height);
    if !targets.is_empty() {
        send(app, UserAction::RequestAvatars(targets));
    }
}

fn sidebar_top(app: &mut App) -> Task<Message> {
    app.sidebar_offset = 0.0;
    operation::scroll_to(
        sidebar::SCROLL_ID,
        operation::AbsoluteOffset {
            x: None,
            y: Some(0.0),
        },
    )
}

fn key_event(app: &mut App, event: keyboard::Event) -> Task<Message> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return Task::none();
    };
    if matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) {
        if app.pasted_photo.is_some() {
            return update(app, Message::CancelPaste);
        }
        app.cancel_paste();
        if app.state.emoji_open && !app.settings_open && !app.drawer_open && !app.about_open {
            return update(app, Message::Action(UserAction::CloseEmoji));
        }
        if app.settings_open && app.settings_page == SettingsPage::Proxy {
            if app.proxy_menu.take().is_some() {
                return Task::none();
            }
            if app.proxy_adding {
                return update(app, Message::ProxyCancel);
            }
            return update(app, Message::SettingsBack);
        }
        if app.menu.is_some() {
            return update(app, Message::CloseMenu);
        }
        if app.photo_viewer.take().is_some() {
            return Task::none();
        }
        app.menu = None;
        app.pending_delete = None;
        app.emoji_close();
        app.search_open = false;
        app.settings_open = false;
        app.about_open = false;
        app.drawer_open = false;
        if app.profile_open {
            let _ = update(app, Message::CloseProfile);
        }
        app.confirm = None;
        app.forwarding = None;
        if app.state.editing.is_some() {
            send(app, UserAction::CancelEdit);
        } else {
            send(app, UserAction::CancelReply);
        }
        return Task::none();
    }
    if app.pasted_photo.is_some() || app.menu.is_some() {
        return Task::none();
    }
    let logged_in = matches!(app.state.login, LoginStep::LoggedIn);
    if logged_in
        && modifiers.control()
        && matches!(key, keyboard::Key::Character(ref name) if name.eq_ignore_ascii_case("f"))
    {
        app.search_open = true;
        app.emoji_close();
        return operation::focus(search_input_id());
    }
    if logged_in
        && !app.search_open
        && matches!(key, keyboard::Key::Named(keyboard::key::Named::ArrowUp))
        && app.state.draft.is_empty()
    {
        send(app, UserAction::EditLast);
    }
    Task::none()
}

/// Panel draw order: `panel_order` first, then the rail on its configured edge.
///
/// `Side::Top` and `Side::Bottom` have no horizontal rail yet, so they keep the
/// rail at the left/right edge that matches their start.
fn panel_order(config: &LayoutConfig) -> Vec<&'static str> {
    let mut panels: Vec<&'static str> = Vec::new();
    for name in &config.panel_order {
        let known = match name.as_str() {
            "rail" => Some("rail"),
            "sidebar" => Some("sidebar"),
            "chat" => Some("chat"),
            _ => None,
        };
        if let Some(known) = known {
            if !panels.contains(&known) {
                panels.push(known);
            }
        }
    }
    for name in ["rail", "sidebar", "chat"] {
        if !panels.contains(&name) {
            panels.push(name);
        }
    }
    panels.retain(|name| *name != "rail");
    if matches!(config.rail_side, Side::Right | Side::Bottom) {
        panels.push("rail");
    } else {
        panels.insert(0, "rail");
    }
    panels
}

/// Render the login screens or the main shell.
pub fn view(app: &App) -> Element<'_, Message> {
    if !matches!(app.state.login, LoginStep::LoggedIn) {
        return login_view(app);
    }
    let tokens = ThemeTokens::default();
    let profile_visible = app.profile_open && app.state.selected.is_some();
    let available = app
        .window_width
        .saturating_sub(u32::from(app.config.rail_width))
        .saturating_sub(u32::from(
            app.config.clamp_sidebar(app.config.sidebar_width),
        ));
    let dock = profile_visible && available >= 640;
    let chat_width = available.saturating_sub(if dock { 320 } else { 0 });
    let center = match app.state.selected {
        Some(_) => feed::view(
            &app.state,
            app.feed_revision,
            chat_width,
            app.preferences.font_percent,
            app.poll_selection.clone(),
        ),
        None => center_widget(
            container(
                text("Select a chat to start messaging")
                    .size(14)
                    .color(tokens.text),
            )
            .padding([4, 12])
            .style(Tokens::badge(tokens.date_pill_bg)),
        )
        .into(),
    };
    let mut chat = Column::new().width(Fill).height(Fill);
    if app.state.selected.is_some() {
        chat = chat.push(header(app, &tokens));
    }
    if !matches!(app.state.status, Status::Online) {
        chat = chat.push(status_banner(app, &tokens));
    } else if !app.notice.is_empty() {
        chat = chat.push(notice_banner(&app.notice, &tokens));
    }
    if app.search_open {
        chat = chat.push(search_panel(app, &tokens));
    }
    if let Some(forwarding) = &app.forwarding {
        chat = chat.push(forward_banner(forwarding, &tokens));
    }
    if let Some(bar) = pinned_bar(app, &tokens) {
        chat = chat.push(bar);
    }
    // Overlay one panel at a time to preserve the feed's scroll position.
    fn overlay(panel: Element<'_, Message>) -> Element<'_, Message> {
        container(panel)
            .width(Fill)
            .height(Fill)
            .align_x(iced::alignment::Horizontal::Left)
            .align_y(iced::alignment::Vertical::Top)
            .into()
    }
    let mut center_stack = stack![container(center).width(Fill).height(Fill)];
    if app.show_latest && app.state.selected.is_some() {
        center_stack = center_stack.push(
            container(
                button(container(text("↓").size(21)).center(40))
                    .padding(0)
                    .on_press(Message::ScrollBottom)
                    .style(Tokens::round_button(tokens.header_bg, tokens.link)),
            )
            .padding(16)
            .align_right(Fill)
            .align_bottom(Fill),
        );
    }
    if app
        .reaction_picker
        .is_some_and(|(chat_id, _)| app.state.selected == Some(chat_id))
    {
        center_stack = center_stack.push(overlay(reaction_picker_panel(app, &tokens)));
    }
    if app
        .text_selection
        .as_ref()
        .is_some_and(|(chat_id, _, _)| app.state.selected == Some(*chat_id))
    {
        center_stack = center_stack.push(overlay(text_selection_panel(app, &tokens)));
    }
    if app.state.emoji_open && app.state.selected.is_some() {
        let close = Message::Action(UserAction::CloseEmoji);
        let shield = mouse_area(Space::new().width(Fill).height(Fill))
            .on_press(close.clone())
            .on_right_press(close);
        let panel = composer::emoji_panel(&app.state, &tokens, app.emoji_tab, chat_width);
        center_stack = center_stack.push(shield).push(
            container(opaque(
                mouse_area(panel).on_scroll(|_| Message::PickerScrollEnd),
            ))
            .padding(6)
            .align_right(Fill)
            .align_bottom(Fill),
        );
    }
    chat = chat.push(center_stack.width(Fill).height(Fill));
    if app.state.selected.is_some() {
        chat = chat.push(composer::view(&app.state, app.config.composer_min_height));
    }
    let rail_panel = rail::view(&app.state, &app.config);
    let sidebar_panel = sidebar::view(
        &app.state,
        &app.config,
        app.sidebar_offset,
        app.sidebar_height,
    );
    let chat_inner = container(chat)
        .width(Fill)
        .height(Fill)
        .style(Tokens::panel(tokens.chat_bg));
    let chat_panel: Element<'_, Message> = if dock {
        // Profile docks right of the chat and shrinks it (tdesktop
        // third column), instead of covering the feed.
        row![chat_inner, profile_panel(app, &tokens)]
            .width(Fill)
            .height(Fill)
            .into()
    } else {
        chat_inner.into()
    };
    let panels = match panel_order(&app.config).as_slice() {
        ["rail", "sidebar", "chat"] => row![rail_panel, sidebar_panel, chat_panel],
        ["rail", "chat", "sidebar"] => row![rail_panel, chat_panel, sidebar_panel],
        ["sidebar", "chat", "rail"] => row![sidebar_panel, chat_panel, rail_panel],
        _ => row![chat_panel, sidebar_panel, rail_panel],
    };
    let shell: Element<'_, Message> = container(panels)
        .width(Fill)
        .height(Fill)
        .style(Tokens::panel(tokens.window_bg))
        .into();
    let shell: Element<'_, Message> = if profile_visible && !dock {
        stack![
            shell,
            mouse_area(Space::new().width(Fill).height(Fill)).on_press(Message::CloseProfile),
            container(opaque(profile_panel(app, &tokens))).align_right(Fill)
        ]
        .into()
    } else {
        shell
    };
    let viewport = iced::Size::new(app.window_width as f32, app.window_height as f32);
    let mut deletion = None;
    match app.menu {
        Some(ContextTarget::Chat(id)) => {
            if let Some(row) = app.state.chats.iter().find(|row| row.id == id) {
                let panel = chat_menu(id, row.pinned, row.archived, row.muted, &tokens);
                return message_menu::layer(
                    shell,
                    panel,
                    app.popup.anchor,
                    viewport,
                    7. * 36. + 9.,
                    &tokens,
                );
            }
        }
        Some(ContextTarget::Message { chat, id }) if app.state.selected == Some(chat) => {
            if let Some(m) = app.state.open_messages().iter().find(|m| m.id == id) {
                if app.pending_delete == Some((chat, id)) {
                    if let Some(rights) = app.popup.rights {
                        deletion = Some(message_menu::confirm(m, rights, &tokens));
                    }
                } else {
                    let pinned = app.state.pinned_chat == Some(chat)
                        && app
                            .state
                            .pinned_message
                            .as_ref()
                            .is_some_and(|p| p.id == id);
                    let (panel, height) = message_menu::view(m, &app.popup, pinned, &tokens);
                    return message_menu::layer(
                        shell,
                        panel,
                        app.popup.anchor,
                        viewport,
                        height,
                        &tokens,
                    );
                }
            }
        }
        _ => {}
    }
    let modal = if let Some(pending) = &app.pasted_photo {
        let preview = image(pending.handle.clone())
            .width(app.window_width.saturating_sub(72).min(460))
            .height(app.window_height.saturating_sub(215).min(360))
            .content_fit(ContentFit::Contain);
        let controls = row![
            Space::new().width(Fill),
            button("Cancel")
                .on_press(Message::CancelPaste)
                .style(Tokens::flat_button(tokens.header_bg, tokens.link)),
            button("Send").on_press(Message::ConfirmPaste)
        ]
        .spacing(10);
        let card = container(
            column![
                text("Send photo").size(17).color(tokens.text),
                preview,
                text_input("Caption", &pending.caption)
                    .id(iced::widget::Id::new("photo-caption"))
                    .on_input(Message::PhotoCaption)
                    .on_submit(Message::ConfirmPaste)
                    .padding(8),
                controls
            ]
            .spacing(12),
        )
        .width(app.window_width.saturating_sub(32).min(500))
        .padding(20)
        .style(Tokens::panel(tokens.header_bg));
        Some((center_widget(opaque(card)).into(), Message::CancelPaste))
    } else if let Some(card) = deletion {
        Some((center_widget(opaque(card)).into(), Message::CloseMenu))
    } else if let Some(card) = confirm_card(app, &tokens) {
        Some((center_widget(opaque(card)).into(), Message::ConfirmNo))
    } else if app.drawer_open {
        Some((
            overlay(opaque(drawer_panel(app, &tokens))),
            Message::ToggleDrawer,
        ))
    } else if app.settings_open {
        Some((
            center_widget(opaque(settings_panel(app, &tokens))).into(),
            if app.proxy_adding {
                Message::ProxyCancel
            } else {
                Message::ToggleSettings
            },
        ))
    } else if app.about_open {
        Some((
            center_widget(opaque(about_panel(app, &tokens))).into(),
            Message::ToggleAbout,
        ))
    } else {
        None
    };
    if let Some((panel, close)) = modal {
        let backdrop = mouse_area(opaque(
            container(Space::new())
                .width(Fill)
                .height(Fill)
                .style(Tokens::panel(Color::from_rgba(0., 0., 0., 0.55))),
        ))
        .on_press(close);
        return stack![shell, backdrop, panel].into();
    }
    if let Some(viewer) = &app.photo_viewer {
        let backdrop = mouse_area(container(Space::new()).width(Fill).height(Fill).style(|_| {
            container::Style {
                background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.88).into()),
                ..container::Style::default()
            }
        }))
        .on_press(Message::ClosePhoto);
        let viewer = center_widget(opaque(photo_viewer(
            viewer,
            app.window_width,
            app.window_height,
            &tokens,
        )));
        stack![shell, backdrop, viewer].into()
    } else {
        message_menu::without_popup(shell)
    }
}

fn photo_viewer(
    viewer: &PhotoViewer,
    window_width: u32,
    window_height: u32,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    let max_width = (window_width as f32 * 0.92).max(400.0);
    let max_height = (window_height as f32 * 0.92).max(320.0);
    let make_image = |width: iced::Length, height: iced::Length| -> Element<'_, Message> {
        if let Some(handle) = &viewer.image {
            image(handle.clone())
                .width(width)
                .height(height)
                .content_fit(ContentFit::Contain)
                .into()
        } else if let Some(raster) = &viewer.preview_image {
            image(crate::avatar::handle_plain(raster))
                .width(width)
                .height(height)
                .content_fit(ContentFit::Contain)
                .into()
        } else {
            container(text("Loading photo…").size(14).color(tokens.text))
                .width(width)
                .height(height)
                .center_x(Fill)
                .center_y(Fill)
                .into()
        }
    };
    // Past fit-to-window the image renders at the zoomed size inside a
    // scrollable, so every part of the photo can be scrolled into view.
    let photo: Element<'_, Message> = if viewer.zoom > 1.0 {
        scrollable(make_image(
            iced::Length::Fixed(max_width * viewer.zoom),
            iced::Length::Fixed(max_height * viewer.zoom),
        ))
        .width(Fill)
        .height(Fill)
        .into()
    } else {
        container(make_image(Fill, Fill))
            .width(Fill)
            .height(Fill)
            .center_x(Fill)
            .center_y(Fill)
            .into()
    };
    let mut content = column![
        row![
            text("Photo").size(14).color(tokens.text),
            Space::new().width(Fill),
            button(text("−").size(14).color(tokens.text))
                .on_press(Message::PhotoZoomOut)
                .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
            text(format!("{}%", zoom_percent(viewer.zoom)))
                .size(12)
                .color(tokens.muted),
            button(text("+").size(14).color(tokens.text))
                .on_press(Message::PhotoZoomIn)
                .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
            button(text("Fit").size(12).color(tokens.text))
                .on_press(Message::PhotoZoomReset)
                .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
            button(text("✕").size(16).color(tokens.text))
                .on_press(Message::ClosePhoto)
                .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
        ]
        .align_y(iced::alignment::Vertical::Center),
        photo,
    ]
    .width(Fill)
    .height(Fill)
    .spacing(8);
    if let Some(error) = &viewer.error {
        content = content.push(
            text(format!("Could not load original photo: {error}"))
                .size(12)
                .color(tokens.danger),
        );
    } else if viewer.image.is_none() {
        content = content.push(
            text("Loading original resolution…")
                .size(12)
                .color(tokens.muted),
        );
    }
    container(content)
        .width(iced::Length::Fixed(max_width))
        .height(iced::Length::Fixed(max_height))
        .padding(12)
        .style(Tokens::panel(tokens.chat_bg))
        .into()
}

fn status_banner<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let label = match &app.state.status {
        Status::Error(text) => format!("Offline: {text}"),
        Status::Offline => "Offline".to_owned(),
        Status::Connecting => "Connecting…".to_owned(),
        Status::Online => String::new(),
    };
    row![
        text(crate::sidebar::ellipsis(&label, 90))
            .size(12)
            .color(tokens.danger),
        Space::new().width(Fill),
        button(text("Retry").size(12).color(tokens.text))
            .on_press_maybe((app.state.status != Status::Connecting).then_some(Message::Reconnect))
            .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
    ]
    .width(Fill)
    .padding([4, 10])
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

fn notice_banner<'a>(notice: &'a str, tokens: &ThemeTokens) -> Element<'a, Message> {
    container(text(notice).size(12).color(tokens.text))
        .width(Fill)
        .padding([4, 10])
        .style(Tokens::panel(tokens.header_bg))
        .into()
}

/// Forward mode reminder with a way out; sidebar clicks toggle targets
/// until the user confirms.
fn forward_banner<'a>(forwarding: &Forwarding, tokens: &ThemeTokens) -> Element<'a, Message> {
    let count = forwarding.targets.len();
    container(
        row![
            text(format!(
                "Forward message #{} — {count} chats selected",
                forwarding.id
            ))
            .size(12)
            .color(tokens.text),
            button(text("Forward").size(12).color(tokens.text))
                .padding([2, 8])
                .on_press_maybe((count > 0).then_some(Message::ConfirmForward))
                .style(Tokens::flat_button(tokens.chat_bg, tokens.text)),
            button(text("Cancel").size(12).color(tokens.text))
                .padding([2, 8])
                .on_press(Message::CancelForward)
                .style(Tokens::flat_button(tokens.chat_bg, tokens.text)),
        ]
        .spacing(8)
        .align_y(iced::alignment::Vertical::Center),
    )
    .width(Fill)
    .padding([4, 10])
    .style(Tokens::panel(tokens.header_bg))
    .into()
}

/// Stable id so Ctrl+F and the header button can focus the search field.
const SEARCH_INPUT_ID: &str = "chat-search";
/// How many search hits fit above the feed without hiding it.
const SEARCH_RESULT_LIMIT: usize = 8;

const fn search_input_id() -> iced::widget::Id {
    iced::widget::Id::new(SEARCH_INPUT_ID)
}

fn search_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let mut panel = Column::new().width(Fill).spacing(2).padding([4, 10]);
    panel = panel.push(
        row![
            text_input("Search messages", &app.state.query)
                .id(search_input_id())
                .on_input(Message::SearchInput)
                .width(Fill),
            button(text("✕").size(12).color(tokens.muted))
                .on_press(Message::ToggleSearch)
                .style(Tokens::flat_button(tokens.header_bg, tokens.muted)),
        ]
        .spacing(6),
    );
    if app.state.query.trim().is_empty() {
        return panel.into();
    }
    if app.state.search.is_empty() {
        return panel
            .push(text("No results").size(12).color(tokens.muted))
            .into();
    }
    for hit in app.state.search.iter().take(SEARCH_RESULT_LIMIT) {
        panel = panel.push(search_hit_row(hit, tokens));
    }
    panel.into()
}

fn search_hit_row<'a>(
    hit: &'a tg_app::model::SearchHit,
    tokens: &ThemeTokens,
) -> Element<'a, Message> {
    let detail = if hit.snippet.is_empty() {
        hit.title.clone()
    } else {
        format!("{} — {}", hit.title, hit.snippet)
    };
    button(
        text(detail)
            .size(12)
            .color(tokens.text)
            .width(Fill)
            .wrapping(Wrapping::WordOrGlyph),
    )
    .width(Fill)
    .padding([2, 4])
    .on_press(Message::OpenSearchHit {
        chat: hit.chat_id,
        id: hit.message_id,
    })
    .style(Tokens::flat_button(tokens.header_bg, tokens.text))
    .into()
}

/// About/diagnostics panel (FINISH-1 item 7): versions, renderer,
/// backend/route/DC and directory *sizes* only — no paths' contents,
/// ids or credentials are shown.
fn about_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    fn line<'a>(label: &'static str, value: String, tokens: &ThemeTokens) -> Element<'a, Message> {
        row![
            text(label).size(12).color(tokens.muted).width(120),
            text(value).size(12).color(tokens.text),
        ]
        .spacing(8)
        .into()
    }
    fn size(bytes: Option<u64>) -> String {
        match bytes {
            Some(bytes) => format_bytes(bytes),
            None => "…".into(),
        }
    }
    let backend = match app.mode {
        Mode::Mock => "mock",
        Mode::Real => match app.backend {
            Backend::Grammers => "grammers (frozen escape hatch)",
            Backend::Tdlib => "tdlib",
        },
    };
    let dc = match app.mode {
        Mode::Mock => "mock",
        Mode::Real if app.backend == Backend::Tdlib && app.use_test_dc => "test",
        Mode::Real if app.backend == Backend::Tdlib => "prod",
        Mode::Real => "grammers",
    };
    let panel = column![
        row![
            text("About tg-rs")
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..iced::Font::default()
                })
                .size(17)
                .color(tokens.text),
            Space::new().width(Fill),
            button(text("✕").size(14).color(tokens.muted))
                .on_press(Message::ToggleAbout)
                .style(Tokens::flat_button(tokens.window_bg, tokens.muted)),
        ]
        .width(Fill),
        line("Version", env!("CARGO_PKG_VERSION").to_owned(), tokens),
        line("Git", git_hash().to_owned(), tokens),
        line(
            "TDLib (pinned)",
            tg_app::PINNED_TDLIB_VERSION.to_owned(),
            tokens,
        ),
        line("Backend", backend.to_owned(), tokens),
        line("Data center", dc.to_owned(), tokens),
        line("Proxy route", route_short(app).to_owned(), tokens,),
        line("Renderer", app.graphics.renderer(), tokens),
        line("Adapter", app.graphics.adapter.clone(), tokens),
        line("tdlib db size", size(app.about_db_bytes), tokens),
        line("tdlib files size", size(app.about_files_bytes), tokens),
    ]
    .spacing(6)
    .padding(16);
    container(panel)
        .width(440)
        .style(Tokens::card(tokens.window_bg, tokens.divider))
        .into()
}

fn settings_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    match app.settings_page {
        SettingsPage::Root => settings_card(tokens, "Settings", false, settings_root(app, tokens)),
        SettingsPage::Chat => settings_card(
            tokens,
            "Chat Settings",
            true,
            settings_chat_page(app, tokens),
        ),
        SettingsPage::Notifications => settings_card(
            tokens,
            "Notifications and Sounds",
            true,
            settings_notifications_page(app, tokens),
        ),
        SettingsPage::Performance => {
            settings_card(tokens, "Performance", true, settings_graphics(app, tokens))
        }
        SettingsPage::Advanced => settings_card(
            tokens,
            "Advanced",
            true,
            settings_advanced_page(app, tokens),
        ),
        SettingsPage::Proxy if app.proxy_adding => proxy_editor(app, tokens),
        SettingsPage::Proxy => settings_proxy_page(app, tokens),
        SettingsPage::Folders => settings_card(
            tokens,
            "Chat Folders",
            true,
            settings_folders_page(app, tokens),
        ),
    }
}

/// Modal card scaffold: back arrow on
/// sub-pages, title, close cross, divider, scrollable body.
fn settings_card<'a>(
    tokens: &ThemeTokens,
    title: &'static str,
    show_back: bool,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let back: Element<'a, Message> = if show_back {
        button(crate::icons::icon("arrow-left", 18))
            .on_press(Message::SettingsBack)
            .style(Tokens::flat_button(tokens.window_bg, tokens.muted))
            .into()
    } else {
        Space::new().width(4).into()
    };
    let header = row![
        back,
        text(title)
            .font(iced::Font {
                weight: iced::font::Weight::Semibold,
                ..iced::Font::default()
            })
            .size(17)
            .color(tokens.text),
        Space::new().width(Fill),
        button(text("✕").size(14).color(tokens.muted))
            .on_press(Message::ToggleSettings)
            .style(Tokens::flat_button(tokens.window_bg, tokens.muted)),
    ]
    .align_y(iced::alignment::Vertical::Center);
    container(
        column![
            header,
            container(Space::new().height(1).width(Fill)).style(Tokens::panel(tokens.divider)),
            body,
        ]
        .spacing(8)
        .padding(16),
    )
    .width(400)
    .style(Tokens::card(tokens.window_bg, tokens.divider))
    .into()
}

const fn route_short(app: &App) -> &'static str {
    match app.state.proxy_settings.mode {
        ProxyMode::System => return "Windows system proxy",
        ProxyMode::Direct => return "Direct",
        ProxyMode::Custom(_) => return "Custom proxy",
        ProxyMode::Environment => {}
    }
    match app.proxy_route {
        tg_app::td_real::ProxyRoute::Direct => "Direct",
        tg_app::td_real::ProxyRoute::Native => "MTProto",
        tg_app::td_real::ProxyRoute::Socks => "SOCKS bridge",
    }
}

fn nav_row<'a>(
    td_name: &'static str,
    fallback: &'static str,
    label: &'static str,
    value: Option<String>,
    message: Message,
    tokens: &ThemeTokens,
) -> Element<'a, Message> {
    let glyph: Element<'a, Message> = crate::icons::td_icon(td_name, 22).map_or_else(
        || crate::icons::icon(fallback, 20).into(),
        std::convert::Into::into,
    );
    let mut row = row![glyph, text(label).size(14).color(tokens.text)]
        .spacing(14)
        .align_y(iced::alignment::Vertical::Center);
    if let Some(value) = value {
        row = row
            .push(Space::new().width(Fill))
            .push(text(value).size(14).color(tokens.link));
    } else {
        row = row.push(Space::new().width(Fill));
    }
    button(row.push(crate::icons::icon("chevron-right", 14)))
        .width(Fill)
        .height(44)
        .padding([0, 10])
        .on_press(message)
        .style(Tokens::flat_button(tokens.window_bg, tokens.text))
        .into()
}

fn section_label(label: &'static str, tokens: &ThemeTokens) -> Element<'static, Message> {
    text(label)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..iced::Font::default()
        })
        .size(13)
        .color(tokens.link)
        .into()
}

fn settings_root<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let mut body = column![].spacing(2).width(Fill);
    if let Some(me) = &app.state.me {
        let subtitle = if me.username.is_empty() {
            me.phone.clone()
        } else {
            format!("@{}", me.username)
        };
        body = body.push(
            row![
                container(text(me.initials.clone()).size(22).color(tokens.text))
                    .center(60)
                    .style(Tokens::avatar(tokens.accent)),
                column![
                    text(me.name.clone())
                        .font(iced::Font {
                            weight: iced::font::Weight::Semibold,
                            ..iced::Font::default()
                        })
                        .size(16)
                        .color(tokens.text),
                    text(subtitle).size(13).color(tokens.muted),
                ]
                .spacing(1),
            ]
            .spacing(14)
            .padding([6, 10])
            .align_y(iced::alignment::Vertical::Center),
        );
    }
    body = body
        .push(nav_row(
            "settings_chat__light",
            "message-circle",
            "Chat Settings",
            None,
            Message::OpenSettingsPage(SettingsPage::Chat),
            tokens,
        ))
        .push(nav_row(
            "settings_notifications__light",
            "bell-off",
            "Notifications and Sounds",
            None,
            Message::OpenSettingsPage(SettingsPage::Notifications),
            tokens,
        ))
        .push(nav_row(
            "settings_battery__light",
            "settings",
            "Performance",
            Some(app.graphics.renderer()),
            Message::OpenSettingsPage(SettingsPage::Performance),
            tokens,
        ))
        .push(nav_row(
            "settings_advanced__light",
            "settings",
            "Advanced",
            Some(route_short(app).to_owned()),
            Message::OpenSettingsPage(SettingsPage::Advanced),
            tokens,
        ))
        .push(nav_row(
            "settings_night__light",
            "eye",
            "Theme",
            Some(match app.preferences.theme {
                persist::ThemePref::Dark => "Dark".into(),
                persist::ThemePref::Light => "Light".into(),
            }),
            Message::ToggleTheme,
            tokens,
        ))
        .push(nav_row(
            "settings_folders__light",
            "folder",
            "Chat Folders",
            Some(
                app.state
                    .folders
                    .iter()
                    .filter(|folder| folder.id >= 1000)
                    .count()
                    .to_string(),
            ),
            Message::OpenSettingsPage(SettingsPage::Folders),
            tokens,
        ))
        .push(nav_row(
            "menu_info__light",
            "info",
            "About",
            None,
            Message::ToggleAbout,
            tokens,
        ))
        .push(container(Space::new().height(1).width(Fill)).style(Tokens::panel(tokens.divider)))
        .push(setting_button(
            "Log out",
            Message::Action(UserAction::Logout),
            tokens,
        ));
    body.into()
}

fn settings_chat_page<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let percent = app.preferences.font_percent;
    let font = row![
        text("Font size").size(14).color(tokens.text),
        crate::controls::percent_slider(percent, tokens),
        text(format!("{percent}%")).size(13).color(tokens.link),
    ]
    .spacing(12)
    .padding([6, 10])
    .align_y(iced::alignment::Vertical::Center);
    column![
        section_label("Appearance", tokens),
        font,
        section_label("Messages", tokens),
        toggle_row(
            "Send with Enter",
            app.preferences.send_by_enter,
            Message::ToggleSendByEnter,
            tokens,
        ),
        toggle_row(
            "Sender avatars",
            app.preferences.show_sender_avatars,
            Message::ToggleSenderAvatars,
            tokens,
        ),
        toggle_row(
            "View counts",
            app.preferences.show_views,
            Message::ToggleShowViews,
            tokens,
        ),
    ]
    .spacing(4)
    .width(Fill)
    .into()
}

fn settings_notifications_page<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let body = column![
        toggle_row(
            "Unread counters",
            app.preferences.show_unread_count,
            Message::ToggleUnreadCount,
            tokens,
        ),
        toggle_row(
            "Auto-download photo and sticker previews",
            app.preferences.auto_download_media,
            Message::ToggleAutoDownloadMedia,
            tokens,
        ),
    ];
    #[cfg(windows)]
    let body = body.push(toggle_row(
        "Tray notifications",
        app.preferences.show_tray_icon,
        Message::ToggleTrayIcon,
        tokens,
    ));
    body.spacing(4).width(Fill).into()
}

fn settings_graphics<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    use iced::widget::radio;
    use persist::{GraphicsApi, RendererPref};

    let prefs = &app.preferences;
    let mut body = column![
        section_label("Graphics · Running now", tokens),
        text(app.graphics.renderer()).size(15).color(tokens.text),
        text(&app.graphics.adapter).size(13).color(tokens.muted),
    ]
    .spacing(9)
    .width(Fill);
    if let Some(reason) = app.launch.fallback(&app.graphics.backend) {
        body = body.push(text(reason).size(13).color(tokens.danger));
    }
    if let Some(note) = app.launch.override_note {
        body = body.push(text(note).size(13).color(tokens.muted));
    }
    body = body.push(section_label("Renderer", tokens));
    for (value, label) in [
        (RendererPref::Auto, "Auto (tiny-skia)"),
        (RendererPref::TinySkia, "tiny-skia · Software"),
        (RendererPref::Wgpu, "wgpu · Hardware acceleration"),
    ] {
        body = body.push(
            radio(label, value, Some(prefs.renderer), Message::SetRenderer)
                .size(18)
                .text_size(14)
                .width(Fill),
        );
    }
    if prefs.renderer == RendererPref::Wgpu {
        body = body.push(section_label("Graphics API", tokens));
        for &api in graphics::apis(cfg!(windows)) {
            let label = match api {
                GraphicsApi::Auto if cfg!(windows) => "Auto (DirectX 12)",
                GraphicsApi::Auto => "Auto (system default)",
                GraphicsApi::Vulkan => "Vulkan",
                GraphicsApi::Dx12 => "DirectX 12",
                GraphicsApi::Gl => "OpenGL",
            };
            body = body.push(
                radio(
                    label,
                    api,
                    Some(prefs.graphics_api),
                    Message::SetGraphicsApi,
                )
                .size(18)
                .text_size(14)
                .width(Fill),
            );
        }
    }
    let hint = if app.mode == Mode::Mock {
        "Demo mode: choices are temporary. In the client, restart to apply changes."
    } else {
        "Restart tg-rs to apply changes. Saved wgpu settings allow fallback to tiny-skia."
    };
    scrollable(
        body.push(text(hint).size(13).color(tokens.muted))
            .padding([4, 10]),
    )
    .height(iced::Length::Shrink)
    .into()
}

fn settings_advanced_page<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let storage_label = match app.preferences.storage_limit {
        tg_app::persist::StorageLimit::MiB500 => "Files cache: 500 MiB",
        tg_app::persist::StorageLimit::Gib1 => "Files cache: 1 GiB",
        tg_app::persist::StorageLimit::Gib2 => "Files cache: 2 GiB",
        tg_app::persist::StorageLimit::Gib5 => "Files cache: 5 GiB",
    };
    let storage_size = text(match app.storage_bytes {
        Some(bytes) => format!("Files on disk: {}", format_bytes(bytes)),
        None => "Files on disk: …".to_owned(),
    })
    .size(12)
    .color(tokens.muted);
    let body = column![
        section_label("Connection", tokens),
        nav_row(
            "settings_download__light",
            "file-down",
            "Connection type",
            Some(route_short(app).to_owned()),
            Message::OpenSettingsPage(SettingsPage::Proxy),
            tokens,
        ),
    ];
    #[cfg(windows)]
    let body = body.push(section_label("System integration", tokens)).push(
        row![
            crate::controls::checkbox(
                app.preferences.show_tray_icon,
                Message::ToggleTrayIcon,
                tokens,
            ),
            text("Show tray icon").size(14).color(tokens.text),
        ]
        .spacing(12)
        .padding([6, 10])
        .align_y(iced::alignment::Vertical::Center),
    );
    body.push(section_label("Data and storage", tokens))
        .push(setting_button(
            storage_label,
            Message::CycleStorageLimit,
            tokens,
        ))
        .push(storage_size)
        .push(setting_button(
            "Clear cache",
            Message::Action(UserAction::ClearCache),
            tokens,
        ))
        .spacing(4)
        .width(Fill)
        .into()
}

/// Reset the folder form to a fresh create state.
fn reset_folder_form(app: &mut App) {
    app.folder_form_title.clear();
    app.folder_form_icon = 7; // Custom
    app.folder_editing = None;
    app.folder_flags = [false; 8];
    app.folder_pinned.clear();
    app.folder_error = None;
}

/// Validate the folder form into a creation/edit spec. Title limit
/// 1–12 chars comes from the `TDLib` `ChatFolderName` contract.
fn build_folder_spec(app: &App) -> Result<tg_app::model::FolderSpec, String> {
    let title = app.folder_form_title.trim().to_owned();
    let chars = title.chars().count();
    if chars == 0 || chars > 12 {
        return Err("Folder name must be 1–12 characters".into());
    }
    let f = &app.folder_flags;
    Ok(tg_app::model::FolderSpec {
        title,
        icon_name: FOLDER_ICON_CHOICES[app.folder_form_icon].0.to_owned(),
        color_id: -1,
        pinned_chat_ids: app.folder_pinned.clone(),
        included_chat_ids: Vec::new(),
        excluded_chat_ids: Vec::new(),
        include_contacts: f[0],
        include_non_contacts: f[1],
        include_bots: f[2],
        include_groups: f[3],
        include_channels: f[4],
        exclude_muted: f[5],
        exclude_read: f[6],
        exclude_archived: f[7],
    })
}

/// Parse a proxy form port (form field 1).
fn parse_proxy_port(raw: &str) -> Option<u16> {
    if !raw.trim().bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let port: u16 = raw.trim().parse().ok()?;
    (port >= 1).then_some(port)
}

/// Validate the proxy form into a creation spec.
fn build_proxy_spec(app: &App) -> Result<tg_app::model::ProxySpec, String> {
    let raw = app.proxy_host.trim();
    let host = if let Ok(ip) = raw.parse::<std::net::IpAddr>() {
        ip.to_string()
    } else if let Some(ip) = raw
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .and_then(|v| v.parse::<std::net::Ipv6Addr>().ok())
    {
        ip.to_string()
    } else if raw.len() <= 253
        && !raw.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && raw.trim_end_matches('.').split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        && !raw.ends_with("..")
    {
        raw.to_owned()
    } else {
        return Err("Enter a hostname or IP address without a scheme or port".into());
    };
    let Some(port) = parse_proxy_port(&app.proxy_port) else {
        return Err("Enter a valid port (1-65535)".into());
    };
    let mut spec = tg_app::model::ProxySpec {
        kind: app.proxy_kind,
        host,
        port,
        secret: String::new(),
        username: String::new(),
        password: String::new(),
    };
    if app.proxy_keep_auth {
        return Ok(spec);
    }
    if app.proxy_kind != ProxySpecKind::Mtproto {
        if app.proxy_username.is_empty() && !app.proxy_password.is_empty() {
            return Err("Enter a username for this password".into());
        }
        if [&app.proxy_username, &app.proxy_password].iter().any(|s| {
            s.chars().any(char::is_control)
                || (app.proxy_kind == ProxySpecKind::Socks5 && s.len() > 255)
        }) {
            return Err("Invalid username or password".into());
        }
        spec.username.clone_from(&app.proxy_username);
        spec.password.clone_from(&app.proxy_password);
    } else {
        let secret = app.proxy_secret.trim().to_owned();
        if secret.is_empty() {
            return Err("Enter the MTProto secret".into());
        }
        if !secret.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("MTProto secret must be hexadecimal".into());
        }
        let valid = match secret.len() {
            32 => true,
            34 => secret[..2].eq_ignore_ascii_case("dd"),
            36..=398 => secret.len().is_multiple_of(2) && secret[..2].eq_ignore_ascii_case("ee"),
            _ => false,
        };
        if !valid {
            return Err("Invalid MTProto secret length or prefix".into());
        }
        spec.secret = secret;
    }
    Ok(spec)
}

fn folder_server_id(id: i64) -> Option<i32> {
    i32::try_from(id.checked_sub(tg_app::td_real::FOLDER_OFFSET)?)
        .ok()
        .filter(|id| *id > 0)
}

fn settings_folders_page<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    const FLAG_LABELS: [&str; 8] = [
        "Contacts",
        "Non-contacts",
        "Bots",
        "Groups",
        "Channels",
        "Exclude muted",
        "Exclude read",
        "Exclude archived",
    ];
    let custom: Vec<&tg_app::model::Folder> = app
        .state
        .folders
        .iter()
        .filter(|folder| folder.id >= 1000)
        .collect();
    let mut body = column![section_label("My folders", tokens)]
        .spacing(4)
        .width(Fill);
    if custom.is_empty() {
        body = body.push(text("No custom folders yet.").size(13).color(tokens.muted));
    }
    for folder in &custom {
        let Some(server_id) = folder_server_id(folder.id) else {
            continue;
        };
        let glyph: Element<'a, Message> =
            crate::icons::td_icon(&format!("{}__light", folder.icon), 22).map_or_else(
                || crate::icons::icon("folder", 20).into(),
                std::convert::Into::into,
            );
        body = body.push(
            row![
                glyph,
                text(folder.title.clone()).size(14).color(tokens.text),
                Space::new().width(Fill),
                button(text("↑").size(13).color(tokens.muted))
                    .on_press(Message::FolderMove {
                        folder_id: folder.id,
                        dir: -1,
                    })
                    .style(Tokens::flat_button(tokens.window_bg, tokens.muted)),
                button(text("↓").size(13).color(tokens.muted))
                    .on_press(Message::FolderMove {
                        folder_id: folder.id,
                        dir: 1,
                    })
                    .style(Tokens::flat_button(tokens.window_bg, tokens.muted)),
                button(text("Edit").size(13).color(tokens.link))
                    .on_press(Message::FoldersEdit {
                        folder_id: folder.id,
                    })
                    .style(Tokens::flat_button(tokens.window_bg, tokens.link)),
                button(text("Delete").size(13).color(tokens.danger))
                    .on_press(Message::ConfirmDeleteFolder { server_id })
                    .style(Tokens::flat_button(tokens.window_bg, tokens.danger)),
            ]
            .spacing(8)
            .padding([6, 10])
            .align_y(iced::alignment::Vertical::Center),
        );
    }
    body = body
        .push(container(Space::new().height(1).width(Fill)).style(Tokens::panel(tokens.divider)))
        .push(section_label(
            if app.folder_editing.is_some() {
                "Edit folder"
            } else {
                "New folder"
            },
            tokens,
        ))
        .push(
            text_input("Folder name (1-12 chars)", &app.folder_form_title)
                .on_input(Message::FolderTitleEdited)
                .padding(8)
                .width(Fill)
                .style(Tokens::ghost_input(
                    tokens.muted,
                    tokens.text,
                    tokens.accent,
                )),
        );
    let (server_name, td_base) = FOLDER_ICON_CHOICES[app.folder_form_icon];
    body = body.push(
        row![
            button(text("‹").size(18).color(tokens.muted))
                .on_press(Message::FolderIconCycle { dir: -1 })
                .style(Tokens::flat_button(tokens.window_bg, tokens.muted)),
            crate::icons::td_icon(&format!("{td_base}__light"), 24)
                .map_or_else(|| crate::icons::icon("folder", 22).into(), Element::from),
            text(server_name).size(13).color(tokens.muted),
            button(text("›").size(18).color(tokens.muted))
                .on_press(Message::FolderIconCycle { dir: 1 })
                .style(Tokens::flat_button(tokens.window_bg, tokens.muted)),
        ]
        .spacing(10)
        .padding([4, 10])
        .align_y(iced::alignment::Vertical::Center),
    );
    for (index, label) in FLAG_LABELS.iter().enumerate() {
        body = body.push(toggle_row(
            label,
            app.folder_flags[index],
            Message::FolderBoolToggle(index),
            tokens,
        ));
    }
    body = body.push(section_label("Pinned chats", tokens));
    let mut picker = column![].spacing(2).width(Fill);
    for chat in app.state.chats.iter().take(40) {
        let checked = app.folder_pinned.contains(&chat.id);
        picker = picker.push(
            row![
                crate::controls::checkbox(checked, Message::FolderPinToggle(chat.id), tokens,),
                text(chat.title.clone()).size(13).color(tokens.text),
            ]
            .spacing(10)
            .padding([3, 10])
            .align_y(iced::alignment::Vertical::Center),
        );
    }
    body = body.push(
        scrollable(picker)
            .height(150)
            .width(Fill)
            .style(Tokens::themed_scrollbar),
    );
    if let Some(error) = &app.folder_error {
        body = body.push(text(error.clone()).size(12).color(tokens.danger));
    }
    body = body.push(
        row![
            button(text("Cancel").size(14).color(tokens.link))
                .on_press(Message::FolderFormCancel)
                .style(Tokens::flat_button(tokens.window_bg, tokens.link)),
            Space::new().width(Fill),
            button(text("Save folder").size(14).color(tokens.link))
                .on_press(Message::FolderSave)
                .style(Tokens::flat_button(tokens.window_bg, tokens.link)),
        ]
        .width(Fill)
        .padding([6, 10]),
    );
    // The page can exceed the card height with the chat picker:
    // let the whole body scroll inside the modal.
    scrollable(body)
        .height(520)
        .width(Fill)
        .style(Tokens::themed_scrollbar)
        .into()
}

fn proxy_field<'a>(
    placeholder: &'static str,
    value: &'a str,
    field: u8,
    tokens: &ThemeTokens,
) -> Element<'a, Message> {
    text_input(placeholder, value)
        .on_input(move |v| Message::ProxyFormEdited {
            field,
            value: crate::message::ProxyInput(v),
        })
        .secure(matches!(field, 2 | 4))
        .padding(8)
        .width(Fill)
        .style(Tokens::ghost_input(
            tokens.muted,
            tokens.text,
            tokens.accent,
        ))
        .into()
}

fn settings_proxy_page<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    use tg_app::model::ProxyCheck;
    let signing_in = app.state.login != LoginStep::LoggedIn;
    let retry_routes = || {
        use tg_app::td_real::ProxyRoute;
        column![
            text("Retry connection via").size(14).color(tokens.text),
            row![
                proxy_button(
                    "Direct",
                    Message::RetryProxyRoute(ProxyRoute::Direct),
                    tokens
                ),
                proxy_button(
                    "MTProto",
                    Message::RetryProxyRoute(ProxyRoute::Native),
                    tokens
                ),
                proxy_button(
                    "SOCKS bridge",
                    Message::RetryProxyRoute(ProxyRoute::Socks),
                    tokens
                ),
            ]
            .spacing(6)
        ]
        .spacing(6)
    };
    if signing_in && app.actions.is_none() {
        let hint = if matches!(app.state.login, LoginStep::Failed(_)) {
            "TDLib could not start. Check your API settings or retry with another route to manage proxies."
        } else {
            "Starting TDLib… Saved proxies and the editor will appear here."
        };
        return container(
            column![
                text("Proxy settings").size(18).color(tokens.text),
                text(hint).size(14).color(tokens.muted),
                retry_routes(),
                row![
                    Space::new().width(Fill),
                    proxy_button("Close", Message::SettingsBack, tokens)
                ]
            ]
            .spacing(12)
            .padding(20),
        )
        .width(420)
        .style(Tokens::card(tokens.window_bg, tokens.divider))
        .into();
    }
    let menu = |id| {
        button(text("⋮").size(20))
            .padding([3, 12])
            .on_press(Message::ProxyMenu(id))
            .style(Tokens::flat_button(tokens.window_bg, tokens.muted))
    };
    let header = row![
        text("Proxy settings").size(18).color(tokens.text),
        Space::new().width(Fill),
        menu(None)
    ]
    .align_y(iced::Center);
    let mut body = column![header].spacing(10);
    if app.proxy_menu == Some(None) {
        body = body.push(setting_button(
            "Check all proxies",
            Message::Action(UserAction::RefreshProxies),
            tokens,
        ));
        if signing_in {
            body = body.push(retry_routes());
        }
    }
    let settings = app.state.proxy_settings;
    let active = app.state.proxies.iter().find(|p| p.enabled);
    let selected = match settings.mode {
        ProxyMode::System => 1,
        ProxyMode::Custom(_) => 2,
        ProxyMode::Environment if active.is_some() => 2,
        _ => 0,
    };
    let check = |label: &'static str, value, action| {
        row![
            crate::controls::checkbox(value, Message::Action(action), tokens),
            text(label).size(14).color(tokens.text)
        ]
        .spacing(10)
        .align_y(iced::Center)
    };
    let custom = active
        .or_else(|| app.state.proxies.first())
        .map_or(Message::ProxyAdd, |p| {
            Message::Action(UserAction::SetProxyEnabled {
                id: p.id,
                enabled: true,
            })
        });
    let radio = |label: &'static str, index, action: Message| {
        iced::widget::radio(label, index, Some(selected), move |_| action.clone()).size(18)
    };
    body = body
        .push(check(
            "Prefer IPv6",
            settings.ipv6,
            UserAction::SetIpv6(!settings.ipv6),
        ))
        .push(radio(
            "Disable proxy",
            0,
            Message::Action(UserAction::DisableProxies),
        ))
        .push(radio(
            "Use system proxy settings",
            1,
            Message::Action(UserAction::UseSystemProxy),
        ))
        .push(radio("Use custom proxy", 2, custom))
        .push(check(
            "Auto-switch proxies",
            settings.auto_switch,
            UserAction::SetAutoSwitch(!settings.auto_switch),
        ));
    body=body.push(text("If your custom proxy stops responding, auto-switch uses the fastest available server in this list.").size(13).color(tokens.muted));
    if !app.notice.is_empty() {
        body = body.push(text(app.notice.as_str()).size(13).color(tokens.danger));
    }
    let mut list = column![].spacing(4).width(Fill);
    for proxy in &app.state.proxies {
        let id = proxy.id;
        let (label, color) = match proxy.check {
            ProxyCheck::Available(time) if proxy.enabled && app.state.proxy_connected => {
                (format!("online · {} ms", time.as_millis()), tokens.link)
            }
            ProxyCheck::Checking => ("checking…".into(), tokens.muted),
            ProxyCheck::Available(time) => {
                (format!("available · {} ms", time.as_millis()), tokens.link)
            }
            ProxyCheck::Unavailable => ("unavailable".into(), tokens.danger),
        };
        let host = if proxy.host.contains(':') {
            format!("[{}]", proxy.host)
        } else {
            proxy.host.clone()
        };
        let select = Message::Action(UserAction::SetProxyEnabled { id, enabled: true });
        let line = row![
            text(if proxy.enabled { "●" } else { "○" }).color(if proxy.enabled {
                tokens.link
            } else {
                tokens.muted
            }),
            column![
                text(format!("{}   {host}:{}", proxy.kind, proxy.port))
                    .size(14)
                    .color(tokens.text),
                text(label).size(12).color(color)
            ]
            .spacing(3)
            .width(Fill)
        ]
        .spacing(12)
        .align_y(iced::Center);
        list = list.push(
            row![
                button(line)
                    .width(Fill)
                    .padding([8, 4])
                    .on_press(select)
                    .style(Tokens::flat_button(tokens.window_bg, tokens.text)),
                menu(Some(id))
            ]
            .align_y(iced::Center),
        );
        if app.proxy_menu == Some(Some(id)) {
            list = list.push(setting_button("Edit", Message::ProxyEdit(id), tokens));
            list = list.push(setting_button(
                "Remove",
                Message::Action(UserAction::RemoveProxy { id }),
                tokens,
            ));
        }
    }
    if app.state.proxies.is_empty() {
        list = list.push(text("No proxies added").size(13).color(tokens.muted));
    }
    let footer = row![
        Space::new().width(Fill),
        proxy_button("Close", Message::SettingsBack, tokens),
        proxy_button("Add proxy", Message::ProxyAdd, tokens)
    ]
    .spacing(10);
    container(
        column![
            scrollable(body.push(list))
                .height(Fill)
                .style(Tokens::themed_scrollbar),
            footer
        ]
        .spacing(12)
        .padding(20),
    )
    .width(420)
    .height(app.window_height.saturating_sub(40).min(570) as f32)
    .style(Tokens::card(tokens.window_bg, tokens.divider))
    .into()
}

fn proxy_button(
    label: &'static str,
    message: Message,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    button(text(label).size(14))
        .on_press(message)
        .padding([7, 10])
        .style(Tokens::flat_button(tokens.window_bg, tokens.link))
        .into()
}

fn proxy_editor<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let note = match app.proxy_kind {
        ProxySpecKind::Mtproto => "Use the hexadecimal secret provided by the MTProto server.",
        ProxySpecKind::Socks5 => "SOCKS5 accepts a username and password if required.",
        ProxySpecKind::Http => {
            "Use a proxy that supports HTTP CONNECT. Authentication is optional."
        }
    };
    let mut body = column![text(if app.proxy_invite {
        "Connect to this proxy?"
    } else if app.proxy_edit.is_some() {
        "Edit proxy"
    } else {
        "Add proxy"
    })
    .size(18)
    .color(tokens.text)]
    .spacing(12);
    if app.proxy_invite {
        body = body.push(text(format!("{} · {}:{}", app.proxy_kind.label(), app.proxy_host, app.proxy_port)).size(15).color(tokens.text).wrapping(Wrapping::WordOrGlyph))
            .push(text("Only connect if you trust the operator. The proxy can see your IP address. Connecting saves this proxy and changes your current route.").size(13).color(tokens.muted));
        if !app.proxy_secret.is_empty() || !app.proxy_username.is_empty() {
            body = body.push(text("Authentication included").color(tokens.muted).size(13));
        }
    } else {
        for kind in [
            ProxySpecKind::Mtproto,
            ProxySpecKind::Socks5,
            ProxySpecKind::Http,
        ] {
            body = body.push(
                iced::widget::radio(kind.label(), kind, Some(app.proxy_kind), Message::ProxyKind)
                    .size(18),
            );
        }
        body = body.push(text(note).size(13).color(tokens.muted)).push(
            row![
                container(proxy_field("Hostname", &app.proxy_host, 0, tokens)).width(Fill),
                container(proxy_field("Port", &app.proxy_port, 1, tokens)).width(90)
            ]
            .spacing(12),
        );
        if app
            .proxy_edit
            .is_some_and(|(_, original)| original == app.proxy_kind)
        {
            body = body.push(toggle_row(
                "Keep saved credentials",
                app.proxy_keep_auth,
                Message::ProxyKeepAuth,
                tokens,
            ));
        }
        if !app.proxy_keep_auth && app.proxy_kind != ProxySpecKind::Mtproto {
            body = body
                .push(proxy_field(
                    "Username (optional)",
                    &app.proxy_username,
                    3,
                    tokens,
                ))
                .push(proxy_field(
                    "Password (optional)",
                    &app.proxy_password,
                    4,
                    tokens,
                ));
        } else if !app.proxy_keep_auth {
            body = body.push(proxy_field(
                "MTProto secret (hex)",
                &app.proxy_secret,
                2,
                tokens,
            ));
        }
    }
    if let Some(error) = &app.proxy_error {
        body = body.push(text(error.clone()).size(12).color(tokens.danger));
    }
    body = body.push(row![
        Space::new().width(Fill),
        proxy_button("Cancel", Message::ProxyCancel, tokens),
        proxy_button(
            if app.proxy_invite { "Connect" } else { "Save" },
            Message::ProxyAddSubmit,
            tokens
        )
    ]);
    container(body.padding(20))
        .width(420)
        .style(Tokens::card(tokens.window_bg, tokens.divider))
        .into()
}

/// Boolean setting with the label on the left and toggle on the right.
fn toggle_row(
    label: &'static str,
    on: bool,
    message: Message,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    row![
        text(label).size(14).color(tokens.text),
        Space::new().width(Fill),
        crate::controls::toggle(on, message, tokens),
    ]
    .width(Fill)
    .padding([6, 10])
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

/// Full-width settings row button (label at the card's left inset).
fn setting_button(
    label: &'static str,
    message: Message,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    button(text(label).size(14).color(tokens.text))
        .width(Fill)
        .padding([9, 10])
        .on_press(message)
        .style(Tokens::flat_button(tokens.window_bg, tokens.text))
        .into()
}

/// Apply a text-editor action read-only: selection/cursor/scroll pass
/// through, every text-mutating edit is dropped. Copying is handled by
/// the widget itself (clipboard), never via an edit action.
fn apply_readonly_action(content: &mut TextContent, action: text_editor::Action) {
    if !action.is_edit() {
        content.perform(action);
    }
}

/// Read-only text-selection overlay (FINISH-1 item 5): a `TextEditor`
/// whose edit actions are ignored, so the message text can be selected
/// and copied but never changed from here.
fn text_selection_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let Some((_, _, content)) = &app.text_selection else {
        return text("").into();
    };
    let header = row![
        text("Message text — select to copy")
            .size(12)
            .color(tokens.muted),
        Space::new().width(Fill),
        button(text("✕").size(12).color(tokens.muted))
            .on_press(Message::CloseTextSelection)
            .style(Tokens::flat_button(tokens.header_bg, tokens.muted)),
    ]
    .width(Fill);
    let editor = text_editor::TextEditor::new(content)
        .placeholder("No text")
        .height(160)
        .on_action(Message::TextSelectionAction);
    container(column![header, editor].spacing(6))
        .width(Fill)
        .padding(8)
        .style(Tokens::panel(tokens.header_bg))
        .into()
}

/// Available-reactions picker for the targeted message. Options
/// arrive via `Delta::AvailableReactions`; until they match the target
/// the panel says so instead of showing a stale set. Choosing an emoji
/// reuses the optimistic `React` path (rollback on server rejection).
fn reaction_picker_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let mut row = iced::widget::row![].spacing(4);
    let matching = match (&app.reaction_picker, &app.state.reaction_options) {
        (Some((chat, id)), Some((c, m, emojis))) if c == chat && m == id => {
            Some((*chat, *id, emojis))
        }
        _ => None,
    };
    match matching {
        Some((chat, id, emojis)) => {
            for emoji in emojis {
                row = row.push(
                    button(text(emoji.as_str()).size(20))
                        .on_press(Message::Action(UserAction::React {
                            chat,
                            id,
                            emoji: emoji.clone(),
                        }))
                        .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
                );
            }
        }
        _ => {
            row = row.push(text("Loading reactions…").size(12).color(tokens.muted));
        }
    }
    row = row.push(
        button(text("✕").size(12).color(tokens.muted))
            .on_press(Message::CloseReactionPicker)
            .style(Tokens::flat_button(tokens.header_bg, tokens.muted)),
    );
    container(row)
        .width(Fill)
        .padding(6)
        .style(Tokens::panel(tokens.header_bg))
        .into()
}

fn saved_messages_action(state: &State) -> Option<Message> {
    state
        .saved_messages()
        .map(|chat| Message::DrawerAction(UserAction::SelectChat(chat.id)))
}

/// Main-menu drawer. Only working actions are listed (tdesktop parity):
/// Saved Messages when the chat is loaded, folder jumps, Settings and
/// Log out. Unimplemented entries (new group/channel, contacts) are
/// omitted rather than rendered dead.
fn drawer_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    fn item<'a>(
        td_name: &'static str,
        fallback_icon: &'static str,
        label: &'static str,
        message: Message,
        tokens: &ThemeTokens,
    ) -> Element<'a, Message> {
        // tdesktop main-menu rows: tinted
        // original glyph at 24 px when generated (port 0.3), 15 px
        // label, ~44 px row height, inset 16 px.
        let glyph: Element<'a, Message> = crate::icons::td_icon(td_name, 24).map_or_else(
            || crate::icons::icon(fallback_icon, 22).into(),
            std::convert::Into::into,
        );
        button(
            row![glyph, text(label).size(15).color(tokens.text)]
                .spacing(14)
                .align_y(iced::alignment::Vertical::Center),
        )
        .width(Fill)
        .height(44)
        .padding([0, 16])
        .style(Tokens::flat_button(tokens.window_bg, tokens.text))
        .on_press(message)
        .into()
    }
    let mut panel = column![].spacing(2).padding([10, 0]).width(274);
    // The drawer uses initials from the signed-in account's `getMe` snapshot.
    if let Some(me) = &app.state.me {
        let subtitle = if me.username.is_empty() {
            me.phone.clone()
        } else {
            format!("@{}", me.username)
        };
        panel = panel
            .push(
                column![
                    container(text(me.initials.clone()).size(20).color(Color::WHITE))
                        .center(52)
                        .style(Tokens::avatar(tokens.accent)),
                    column![
                        text(me.name.clone())
                            .font(iced::Font {
                                weight: iced::font::Weight::Semibold,
                                ..iced::Font::default()
                            })
                            .size(16)
                            .color(tokens.text),
                        text(subtitle).size(13).color(tokens.link),
                    ]
                    .spacing(1),
                ]
                .spacing(12)
                .padding([10, 20]),
            )
            .push(
                container(Space::new().height(1).width(Fill))
                    .style(Tokens::panel(tokens.divider))
                    .padding([0, 16]),
            );
    }
    // Original main-menu order for the backed subset: folders first,
    // Saved Messages above Settings.
    panel = panel
        .push(item(
            "menu_chats__light",
            "message-circle",
            "All Chats",
            Message::DrawerAction(UserAction::SelectFolder(0)),
            tokens,
        ))
        .push(item(
            "menu_archive__light",
            "archive",
            "Archived",
            Message::DrawerAction(UserAction::SelectFolder(1)),
            tokens,
        ));
    if let Some(action) = saved_messages_action(&app.state) {
        panel = panel.push(item(
            if app.preferences.theme == persist::ThemePref::Light {
                "menu_saved_messages__muted"
            } else {
                "menu_saved_messages__light"
            },
            "book-bookmark",
            "Saved Messages",
            action,
            tokens,
        ));
    }
    panel = panel
        .push(item(
            "menu_settings__light",
            "settings",
            "Settings",
            Message::ToggleSettings,
            tokens,
        ))
        .push(item(
            "menu_info__light",
            "info",
            "About",
            Message::ToggleAbout,
            tokens,
        ))
        .push(item(
            "",
            "log-out",
            "Log Out",
            Message::DrawerAction(UserAction::Logout),
            tokens,
        ));
    panel = panel.push(
        row![
            text("Night Mode").size(15).color(tokens.text),
            Space::new().width(Fill),
            crate::controls::toggle(
                app.preferences.theme == persist::ThemePref::Dark,
                Message::ToggleTheme,
                tokens
            )
        ]
        .align_y(iced::Center)
        .padding([8, 16]),
    );
    let footer = column![
        text("tg-rs").size(12).color(tokens.muted),
        text(format!("Version {} – About", env!("CARGO_PKG_VERSION")))
            .size(12)
            .color(tokens.muted),
    ]
    .spacing(2)
    .padding([10, 16]);
    let (drawer_bg, drawer_border) = (tokens.window_bg, tokens.divider);
    container(panel.push(Space::new().height(Fill)).push(footer))
        .width(274)
        .height(Fill)
        .style(move |_theme| container::Style {
            background: Some(drawer_bg.into()),
            border: iced::Border {
                width: 1.0,
                color: drawer_border,
                ..iced::Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Whether the pinned bar shows for the current selection.
fn pinned_bar_visible(
    selected: Option<i64>,
    pinned_chat: Option<i64>,
    pinned_id: Option<i64>,
    dismissed: Option<(i64, i64)>,
) -> bool {
    match (selected, pinned_chat, pinned_id) {
        (Some(selected), Some(chat), Some(id)) => selected == chat && dismissed != Some((chat, id)),
        _ => false,
    }
}

/// Pinned-message strip under the header (tdesktop `historyPinnedBg`
/// bar): pin glyph, grey «Pinned Message» caption, message snippet;
/// click jumps to the message, × dismisses for the session.
fn pinned_bar<'a>(app: &'a App, tokens: &ThemeTokens) -> Option<Element<'a, Message>> {
    let pinned = app.state.pinned_message.as_ref()?;
    let chat = app.state.pinned_chat?;
    if !pinned_bar_visible(
        app.state.selected,
        Some(chat),
        Some(pinned.id),
        app.pinned_bar_dismissed,
    ) {
        return None;
    }
    let snippet = if pinned.text.is_empty() {
        "Message".to_owned()
    } else {
        crate::sidebar::ellipsis(&pinned.text, 90)
    };
    let glyph: Element<'a, Message> = crate::icons::td_icon("menu_pin__muted", 18).map_or_else(
        || crate::icons::icon("map-pin", 18).into(),
        std::convert::Into::into,
    );
    let jump = button(
        row![
            glyph,
            column![
                text("Pinned Message").size(12).color(tokens.link),
                text(snippet).size(13).color(tokens.text),
            ]
            .spacing(0),
        ]
        .spacing(10)
        .align_y(iced::alignment::Vertical::Center),
    )
    .width(Fill)
    .padding([6, 12])
    .on_press(Message::OpenSearchHit {
        chat,
        id: Some(pinned.id),
    })
    .style(Tokens::flat_button(tokens.date_pill_bg, tokens.text));
    Some(
        container(
            row![
                jump,
                button(text("✕").size(13).color(tokens.muted))
                    .on_press(Message::DismissPinnedBar)
                    .style(Tokens::flat_button(tokens.date_pill_bg, tokens.muted)),
            ]
            .width(Fill),
        )
        .width(Fill)
        .style(Tokens::panel(tokens.date_pill_bg))
        .into(),
    )
}

/// Centred destructive-confirmation box (tdesktop `boxes/` modals):
/// title, consequence text, Cancel / danger action row.
fn confirm_card<'a>(app: &'a App, tokens: &ThemeTokens) -> Option<Element<'a, Message>> {
    let (title, body, action_label) = match app.confirm? {
        ConfirmAction::ClearHistory(_) => (
            "Clear history?",
            "All messages in this chat will be deleted for everyone. This cannot be undone.",
            "Clear history",
        ),
        ConfirmAction::DeleteChat(_) => (
            "Delete chat?",
            "This chat will be deleted for everyone. This cannot be undone.",
            "Delete chat",
        ),
        ConfirmAction::DeleteFolder(_) => (
            "Delete folder?",
            "The folder will be deleted. Chats inside it stay in All chats.",
            "Delete folder",
        ),
    };
    // Leading avatar/glyph next to the title (tdesktop confirm boxes
    // show the target's avatar there — video frame at 0:27).
    let avatar: Element<'a, Message> = match app.confirm {
        Some(ConfirmAction::DeleteFolder(server_id)) => {
            let glyph: Element<'a, Message> = app
                .state
                .folders
                .iter()
                .find(|folder| folder.id == i64::from(server_id) + 1000)
                .and_then(|folder| crate::icons::td_icon(&format!("{}__light", folder.icon), 24))
                .map_or_else(
                    || crate::icons::icon("folder", 22).into(),
                    std::convert::Into::into,
                );
            container(glyph)
                .center(40)
                .style(Tokens::avatar(tokens.accent))
                .into()
        }
        Some(ConfirmAction::ClearHistory(chat_id) | ConfirmAction::DeleteChat(chat_id)) => {
            match app.state.chats.iter().find(|chat| chat.id == chat_id) {
                Some(chat) if chat.kind == ChatKind::Saved => container(
                    crate::icons::td_icon("menu_saved_messages__light", 22).map_or_else(
                        || crate::icons::icon("book-bookmark", 22).into(),
                        Element::from,
                    ),
                )
                .center(40)
                .style(Tokens::avatar(tokens.accent))
                .into(),
                Some(chat) => container(text(chat.initials.clone()).size(16).color(tokens.text))
                    .center(40)
                    .style(Tokens::avatar(crate::theme::rgb(chat.color)))
                    .into(),
                None => Space::new().width(40).into(),
            }
        }
        None => Space::new().width(40).into(),
    };
    let card = column![
        row![
            avatar,
            text(title)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..iced::Font::default()
                })
                .size(16)
                .color(tokens.text),
        ]
        .spacing(12)
        .align_y(iced::alignment::Vertical::Center),
        text(body).size(13).color(tokens.muted),
        row![
            Space::new().width(Fill),
            button(text("Cancel").size(14).color(tokens.link))
                .on_press(Message::ConfirmNo)
                .style(Tokens::flat_button(tokens.window_bg, tokens.link)),
            button(text(action_label).size(14).color(tokens.danger))
                .on_press(Message::ConfirmYes)
                .style(Tokens::flat_button(tokens.window_bg, tokens.danger)),
        ]
        .spacing(12),
    ]
    .spacing(12)
    .padding(20);
    Some(
        container(card)
            .width(360)
            .style(Tokens::card(tokens.window_bg, tokens.divider))
            .into(),
    )
}

fn profile_photo(state: &State) -> Option<image::Handle> {
    let id = state.profile.as_ref()?.chat_id;
    let chat = state
        .chats
        .iter()
        .find(|chat| chat.id == id && state.selected == Some(id) && chat.has_photo)?;
    state
        .profile_photo
        .as_ref()
        .map(crate::avatar::portrait)
        .or_else(|| chat.avatar.as_ref().map(crate::avatar::handle))
}

fn profile_peer_actions(state: &State) -> bool {
    state
        .chats
        .iter()
        .any(|chat| Some(chat.id) == state.selected && chat.kind == ChatKind::Private)
}

fn profile_value<'a>(
    app: &'a App,
    index: usize,
    value: &'a str,
    tokens: &ThemeTokens,
) -> Element<'a, Message> {
    let (Some(chat), Some(field)) = (app.state.selected, app.profile_fields.get(index)) else {
        return text(value).color(tokens.text).into();
    };
    let (fg, selection) = (tokens.text, tokens.accent.scale_alpha(0.45));
    let editor = text_editor::TextEditor::new(field)
        .font(iced::Font {
            weight: if index == 0 {
                iced::font::Weight::Semibold
            } else {
                iced::font::Weight::Normal
            },
            ..iced::Font::default()
        })
        .size(if index == 0 { 16 } else { 14 })
        .padding(0)
        .wrapping(Wrapping::WordOrGlyph)
        .style(move |_, _| text_editor::Style {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            placeholder: fg,
            value: fg,
            selection,
        })
        .on_action(move |action| Message::ProfileSelect(chat, index, action));
    row![
        container(editor).width(Fill),
        button(
            crate::icons::td_icon("menu_copy__muted", 15)
                .map_or_else(|| Element::from(text("Copy").size(12)), Element::from)
        )
        .on_press_with(move || Message::Copy(value.to_owned()))
        .padding(4)
        .style(Tokens::flat_button(tokens.window_bg, tokens.muted))
    ]
    .spacing(4)
    .width(Fill)
    .into()
}

/// Right-docked profile column (tdesktop third column): peer data
/// from `State.profile` when it matches the open chat, a loading
/// line while the fetch is in flight.
fn profile_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    fn info_row<'a>(
        td_name: &'static str,
        fallback: &'static str,
        label: &'static str,
        value: Element<'a, Message>,
        tokens: &ThemeTokens,
    ) -> Element<'a, Message> {
        let glyph: Element<'a, Message> = crate::icons::td_icon(td_name, 18).map_or_else(
            || crate::icons::icon(fallback, 18).into(),
            std::convert::Into::into,
        );
        row![
            glyph,
            column![text(label).size(12).color(tokens.muted), value,].spacing(1),
        ]
        .spacing(12)
        .padding([4, 0])
        .align_y(iced::alignment::Vertical::Center)
        .into()
    }
    let header_row = row![
        Space::new().width(Fill),
        button(text("✕").size(14).color(tokens.muted))
            .on_press(Message::CloseProfile)
            .style(Tokens::flat_button(tokens.window_bg, tokens.muted)),
    ]
    .width(Fill);
    let matching = app
        .state
        .profile
        .as_ref()
        .filter(|profile| Some(profile.chat_id) == app.state.selected);
    let mut body = Column::new().spacing(10).padding([8, 16]).width(Fill);
    let saved = app
        .state
        .saved_messages()
        .filter(|chat| Some(chat.id) == app.state.selected);
    let message_button = || {
        container(
            button(text("Message").size(14).color(tokens.link))
                .on_press(Message::ProfileMessage)
                .style(Tokens::flat_button(tokens.window_bg, tokens.link)),
        )
        .center_x(Fill)
    };
    match (saved, matching) {
        (Some(chat), _) => {
            let bookmark = container(crate::icons::td_icon("menu_saved_messages__light", 48))
                .center(112)
                .style(Tokens::avatar(tokens.accent));
            body = body.push(container(bookmark).center_x(Fill)).push(
                container(text(chat.title.as_str()).size(16).color(tokens.text)).center_x(Fill),
            );
        }
        (None, Some(profile)) => {
            let avatar: Element<'_, Message> = match profile_photo(&app.state) {
                Some(photo) => image(photo)
                    .width(112)
                    .height(112)
                    .content_fit(ContentFit::Cover)
                    .into(),
                None => container(text(profile.initials.as_str()).size(36).color(tokens.text))
                    .center(112)
                    .style(Tokens::avatar(crate::theme::rgb(profile.color)))
                    .into(),
            };
            body = body
                .push(container(avatar).center_x(Fill))
                .push(profile_value(app, 0, &profile.name, tokens))
                .push(
                    container(
                        text(if profile.online { "online" } else { "" })
                            .size(12)
                            .color(if profile.online {
                                tokens.link
                            } else {
                                tokens.muted
                            }),
                    )
                    .center_x(Fill),
                );
            if profile_peer_actions(&app.state) {
                body = body.push(message_button());
            }
            if !profile.username.is_empty() {
                body = body.push(info_row(
                    "settings_user__muted",
                    "circle-user",
                    "Username",
                    profile_value(app, 1, &profile.username, tokens),
                    tokens,
                ));
            }
            if !profile.phone.is_empty() {
                body = body.push(info_row(
                    "menu_phone__muted",
                    "phone",
                    "Phone",
                    profile_value(app, 2, &profile.phone, tokens),
                    tokens,
                ));
            }
            if !profile.bio.is_empty() {
                body = body.push(info_row(
                    "",
                    "info",
                    "Bio",
                    profile_value(app, 3, &profile.bio, tokens),
                    tokens,
                ));
            }
            // Per-chat notification and blocking controls.
            let chat_id = profile.chat_id;
            let muted = app
                .state
                .chats
                .iter()
                .find(|chat| chat.id == chat_id)
                .is_some_and(|chat| chat.muted);
            body = body
                .push(
                    container(Space::new().height(1).width(Fill))
                        .style(Tokens::panel(tokens.divider)),
                )
                .push(
                    row![
                        text("Notifications").size(14).color(tokens.text),
                        Space::new().width(Fill),
                        crate::controls::toggle(
                            !muted,
                            Message::Action(UserAction::SetMuted {
                                chat: chat_id,
                                muted: !muted,
                            }),
                            tokens,
                        ),
                    ]
                    .width(Fill)
                    .padding([4, 0])
                    .align_y(iced::alignment::Vertical::Center),
                );
            if profile_peer_actions(&app.state) {
                body = body.push(
                    button(
                        text(if profile.blocked { "Unblock" } else { "Block" })
                            .size(14)
                            .color(if profile.blocked {
                                tokens.link
                            } else {
                                tokens.danger
                            }),
                    )
                    .width(Fill)
                    .padding([10, 0])
                    .on_press(Message::Action(UserAction::SetBlocked {
                        chat: chat_id,
                        blocked: !profile.blocked,
                    }))
                    .style(Tokens::flat_button(tokens.window_bg, tokens.text)),
                );
            }
        }
        (None, None) => {
            body = body.push(text("Loading profile…").size(13).color(tokens.muted));
        }
    }
    let (bg, edge) = (tokens.window_bg, tokens.divider);
    container(column![
        header_row.padding([4, 12]),
        scrollable(body).height(Fill)
    ])
    .width(320)
    .height(Fill)
    .style(move |_theme| container::Style {
        background: Some(bg.into()),
        border: iced::Border {
            width: 1.0,
            color: edge,
            ..iced::Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

fn header<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let selected = app.state.selected;
    let row = selected.and_then(|id| app.state.chats.iter().find(|chat| chat.id == id));
    let (title, presence) = header_labels(&app.state, row);
    // The unread count lives in the window title and taskbar overlay, never in
    // the chat header (tdesktop shows the peer name only).
    // Peer block (tdesktop header): 42 px avatar, semibold name,
    // status line below in blue while online/typing. The whole block
    // opens the right-docked profile panel. Saved Messages carries
    // no header avatar in tdesktop.
    let semibold = iced::Font {
        weight: iced::font::Weight::Semibold,
        ..iced::Font::default()
    };
    let no_presence = presence.is_empty();
    let presence_color = if presence.starts_with("online") || presence.starts_with("typing") {
        tokens.link
    } else {
        tokens.muted
    };
    let name_widget = text(title).font(semibold).size(16).color(tokens.text);
    let mut identity_col = column![name_widget].spacing(0);
    if !no_presence {
        identity_col = identity_col.push(text(presence).size(12).color(presence_color));
    }
    let identity: Element<'a, Message> = match selected {
        Some(id) => {
            let avatar: Option<Element<'a, Message>> = row.and_then(|chat| {
                if chat.kind == ChatKind::Saved {
                    return None;
                }
                let pic: Element<'a, Message> = match &chat.avatar {
                    Some(avatar) => image(crate::avatar::handle(avatar))
                        .width(42)
                        .height(42)
                        .content_fit(ContentFit::Cover)
                        .border_radius(21.0)
                        .into(),
                    None => container(text(chat.initials.clone()).size(16).color(tokens.text))
                        .center(42)
                        .style(Tokens::avatar(crate::theme::rgb(chat.color)))
                        .into(),
                };
                Some(pic)
            });
            let block: Element<'a, Message> = match avatar {
                Some(pic) => row![pic, identity_col]
                    .spacing(10)
                    .align_y(iced::Center)
                    .into(),
                None => identity_col.into(),
            };
            button(block)
                .padding([4, 8])
                .on_press(Message::Action(UserAction::OpenProfile(id)))
                .style(Tokens::flat_button(tokens.header_bg, tokens.text))
                .into()
        }
        None => identity_col.into(),
    };
    let mut actions = row![button(
        container(crate::icons::icon("search", 18).style({
            let color = tokens.muted;
            move |_, _| iced::widget::svg::Style { color: Some(color) }
        }))
        .center(38)
    )
    .padding(0)
    .on_press(Message::ToggleSearch)
    .style(Tokens::flat_button(tokens.header_bg, tokens.muted))];
    if let Some(id) = app.state.selected {
        actions = actions.push(
            button(
                container(crate::icons::icon("info", 18).style({
                    let color = tokens.muted;
                    move |_, _| iced::widget::svg::Style { color: Some(color) }
                }))
                .center(38),
            )
            .padding(0)
            .on_press(if app.profile_open {
                Message::CloseProfile
            } else {
                Message::Action(UserAction::OpenProfile(id))
            })
            .style(Tokens::flat_button(tokens.header_bg, tokens.muted)),
        );
        actions = actions.push(
            button(container(text("⋮").size(20).color(tokens.muted)).center(38))
                .padding(0)
                .on_press(Message::OpenMenu(ContextTarget::Chat(id)))
                .style(Tokens::flat_button(tokens.header_bg, tokens.muted)),
        );
    }
    let bar = row![identity, Space::new().width(Fill), actions]
        .width(Fill)
        .spacing(10)
        .padding([0, 12])
        .align_y(iced::alignment::Vertical::Center);
    container(bar)
        .width(Fill)
        .center_y(u32::from(app.config.header_height))
        .style(Tokens::panel(tokens.header_bg))
        .into()
}

fn header_labels<'a>(state: &'a State, chat: Option<&'a Chat>) -> (&'a str, &'a str) {
    let title = chat.map_or("tg-rs", |chat| chat.title.as_str());
    let presence = if chat.is_some_and(|chat| chat.kind == ChatKind::Saved) {
        ""
    } else if state.typing.is_some() {
        "typing"
    } else if let Some(presence) = state.presence.as_deref() {
        presence
    } else if chat.is_some_and(|chat| chat.online) {
        "online"
    } else {
        ""
    };
    (title, presence)
}

fn chat_menu(
    id: i64,
    pinned: bool,
    archived: bool,
    muted: bool,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    use message_menu::{divider, entry};
    column![
        entry(
            "profile",
            "Profile",
            Message::Action(UserAction::OpenProfile(id)),
            tokens
        ),
        entry(
            "read",
            "Mark as read",
            Message::Action(UserAction::MarkRead { chat: id }),
            tokens
        ),
        entry(
            if pinned { "unpin" } else { "pin" },
            if pinned { "Unpin" } else { "Pin" },
            Message::Action(UserAction::Pin {
                chat: id,
                pin: !pinned
            }),
            tokens
        ),
        entry(
            "archive",
            if archived { "Unarchive" } else { "Archive" },
            Message::Action(UserAction::Archive {
                chat: id,
                archive: !archived
            }),
            tokens
        ),
        entry(
            if muted { "unmute" } else { "mute" },
            if muted {
                "Enable notifications"
            } else {
                "Mute"
            },
            Message::Action(UserAction::SetMuted {
                chat: id,
                muted: !muted
            }),
            tokens
        ),
        divider(tokens),
        entry(
            "storage",
            "Clear history",
            Message::ConfirmClearHistory { chat: id },
            tokens
        ),
        entry(
            "delete",
            "Delete chat",
            Message::ConfirmDeleteChat { chat: id },
            tokens
        ),
    ]
    .width(Fill)
    .into()
}

/// Render a login link as a scannable QR raster (module grid + quiet
/// zone). Returns `None` if the link cannot be encoded (oversized).
fn qr_handle(link: &str) -> Option<image::Handle> {
    let raster = qr_raster(link)?;
    Some(crate::avatar::uncached(&raster))
}

/// QR module grid + quiet zone as an RGBA raster (black on white).
fn qr_raster(link: &str) -> Option<Arc<tg_app::model::RasterImage>> {
    let qr = qrcode::QrCode::new(link.as_bytes()).ok()?;
    let modules = u32::try_from(qr.width()).ok()?;
    let dark: Vec<bool> = qr
        .to_colors()
        .iter()
        .map(|color| *color != qrcode::Color::Light)
        .collect();
    const SCALE: u32 = 8;
    const QUIET: u32 = 4;
    let size = (modules + QUIET * 2) * SCALE;
    let mut rgba = vec![255u8; (size * size * 4) as usize];
    for y in 0..modules {
        for x in 0..modules {
            if dark
                .get((y * modules + x) as usize)
                .copied()
                .unwrap_or(false)
            {
                let px = (x + QUIET) * SCALE;
                let py = (y + QUIET) * SCALE;
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        let i = (((py + dy) * size + (px + dx)) * 4) as usize;
                        rgba[i] = 0;
                        rgba[i + 1] = 0;
                        rgba[i + 2] = 0;
                    }
                }
            }
        }
    }
    Some(Arc::new(tg_app::model::RasterImage {
        width: size,
        height: size,
        rgba: Arc::from(rgba),
    }))
}

// A separate process keeps the demo independent of the live TDLib transport.
fn demo_command() -> std::io::Result<std::process::Command> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg("--mock").env("TG_RS_START_MINIMIZED", "0");
    Ok(command)
}

fn login_view(app: &App) -> Element<'_, Message> {
    let tokens = ThemeTokens::default();
    if app.settings_open && app.settings_page == SettingsPage::Proxy {
        return container(settings_panel(app, &tokens))
            .center_x(Fill)
            .center_y(Fill)
            .style(Tokens::panel(tokens.window_bg))
            .into();
    }
    let (title, placeholder) = match app.state.login {
        LoginStep::Phone => ("Sign in", "Phone number"),
        LoginStep::Code { .. } => ("Enter code", "Code"),
        LoginStep::Password { .. } => ("Two-factor authentication", "Password"),
        LoginStep::QrCode(_) => ("QR sign-in", ""),
        LoginStep::Failed(_) => ("Connection failed", ""),
        LoginStep::LoggedIn => ("Sign in", "Phone number"),
    };
    let mut login = column![text(title).size(22).color(tokens.text)];
    match &app.state.login {
        LoginStep::Failed(reason) => {
            login = login.push(text(reason).color(tokens.danger).width(420));
            login = login.push(button("Retry connection").on_press(Message::Reconnect));
        }
        _ if app.state.loading => login = login.push(text("Loading dialogs…")),
        _ if app.actions.is_none() || app.state.status == Status::Connecting => {
            login = login.push(text("Connecting…"));
        }
        LoginStep::QrCode(link) => {
            // The link is token-bearing: render it only as a QR image,
            // never as text (and never log it).
            match qr_handle(link) {
                Some(handle) => {
                    login = login.push(image(handle).width(232).height(232));
                }
                None => {
                    login = login.push(text("QR code unavailable").color(tokens.danger));
                }
            }
            login = login
                .push(
                    text("Scan with Telegram on your phone and confirm there.")
                        .size(13)
                        .color(tokens.muted)
                        .width(420),
                )
                .push(
                    button("I confirmed — continue")
                        .on_press(Message::Action(UserAction::LoginQrWait))
                        .style(Tokens::flat_button(tokens.accent, tokens.text)),
                )
                .push(
                    // Back: TDLib cannot switch from the QR state to phone
                    // entry directly; logout destroys the pending local
                    // auth session, and the SignedOut path reconnects to
                    // a fresh phone form. Nothing was logged in yet.
                    button("Back to phone login")
                        .on_press(Message::Action(UserAction::Logout))
                        .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
                );
            if let Some(error) = &app.login_error {
                login = login.push(text(error).color(tokens.danger).width(420));
            }
        }
        _ => {
            let field = text_input(placeholder, &app.login_value)
                .secure(matches!(app.state.login, LoginStep::Password { .. }))
                .on_input_maybe((!app.login_pending).then_some(Message::LoginInput))
                .on_submit(Message::LoginSubmit)
                .padding(10)
                .width(300);
            login = login.push(field).push(
                button(if app.login_pending {
                    "Please wait…"
                } else {
                    "Continue"
                })
                .on_press_maybe((!app.login_pending).then_some(Message::LoginSubmit))
                .style(Tokens::flat_button(tokens.accent, tokens.text)),
            );
            if let Some(error) = &app.login_error {
                login = login.push(text(error).color(tokens.danger).width(420));
            }
            if matches!(app.state.login, LoginStep::Phone) {
                login = login.push(
                    button("Log in with QR code")
                        .on_press_maybe(
                            (!app.login_pending)
                                .then_some(Message::Action(UserAction::LoginQrCode)),
                        )
                        .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
                );
            }
            if matches!(
                app.state.login,
                LoginStep::Code { .. } | LoginStep::Password { .. }
            ) {
                login = login.push(
                    button("Start over")
                        .on_press_maybe((!app.login_pending).then_some(Message::Reconnect)),
                );
            }
        }
    }
    if app.mode == Mode::Real {
        let mut options = row![].spacing(10).align_y(iced::Center);
        if app.backend == Backend::Tdlib {
            options = options.push(proxy_button(
                "Proxy",
                Message::OpenSettingsPage(SettingsPage::Proxy),
                &tokens,
            ));
        }
        let starting = app.demo == DemoLaunch::Starting;
        login = login.push(
            options.push(
                button(
                    text(if starting {
                        "Opening demo…"
                    } else {
                        "Demo account (Mock)"
                    })
                    .size(14),
                )
                .padding([7, 10])
                .style(Tokens::flat_button(tokens.window_bg, tokens.link))
                .on_press_maybe((!starting).then_some(Message::OpenDemo)),
            ),
        );
        if app.demo == DemoLaunch::Failed {
            login = login.push(
                text("Could not open the demo. Please try again.")
                    .size(13)
                    .color(tokens.danger),
            );
        }
    }
    container(
        login
            .spacing(12)
            .align_x(iced::alignment::Horizontal::Center),
    )
    .center_x(Fill)
    .center_y(Fill)
    .width(Fill)
    .height(Fill)
    .style(Tokens::panel(tokens.window_bg))
    .into()
}

/// Passive subscriptions: worker deltas, keyboard and periodic ticks.
pub fn subscription(app: &App) -> Subscription<Message> {
    let mut subscriptions = vec![
        Subscription::run_with(app.connection_attempt, worker_stream),
        Subscription::run_with("tray-events", |_| crate::tray::events_stream()),
        iced::window::events().filter_map(|(_, event)| match event {
            iced::window::Event::Focused => Some(Message::WindowFocus(true)),
            iced::window::Event::Unfocused => Some(Message::WindowFocus(false)),
            iced::window::Event::Opened { .. } => Some(Message::WindowOpened),
            _ => None,
        }),
        keyboard::listen().map(Message::KeyEvent),
        iced::window::close_requests().map(Message::CloseRequested),
        iced::window::resize_events().map(|(_, size)| Message::Resized(size)),
        time::every(Duration::from_secs(5)).map(|_| Message::Tick),
    ];
    if app.smoke {
        subscriptions.push(time::every(Duration::from_secs(2)).map(|_| Message::SmokeElapsed));
    }
    Subscription::batch(subscriptions)
}

async fn forward_deltas(
    mut deltas: mpsc::UnboundedReceiver<Delta>,
    output: &mut future_mpsc::Sender<Message>,
) {
    while let Some(delta) = deltas.recv().await {
        let _ = output.send(Message::Delta(delta)).await;
    }
}

fn worker_stream(attempt: &u64) -> impl Stream<Item = Message> {
    use iced::futures::StreamExt as _;

    let attempt = *attempt;
    iced::stream::channel(64, async |mut output| {
        let args: Vec<String> = std::env::args().collect();
        let info = startup::detect(&args);
        if info.mode == Mode::Mock {
            let mock = MockTg::new();
            let live = mock.subscribe();
            run_worker(mock, live, true, &mut output).await;
            return;
        }
        let _ = output
            .send(Message::Delta(Delta::Status(Status::Connecting)))
            .await;
        let id = std::env::var("TG_API_ID")
            .ok()
            .and_then(|id| id.parse::<i32>().ok());
        let hash = std::env::var("TG_API_HASH")
            .ok()
            .filter(|hash| !hash.is_empty());
        let (Some(id), Some(hash)) = (id, hash) else {
            let error = "TG_API_ID / TG_API_HASH are missing or invalid".to_owned();
            report_connect_error(&mut output, error).await;
            return;
        };
        // Test DC exists only on the TDLib backend: never pull the
        // production grammers session when it was requested.
        if info.use_test_dc && info.backend != Backend::Tdlib {
            report_connect_error(
                &mut output,
                "TG_TD_USE_TEST_DC requires the TDLib backend (remove TG_BACKEND=grammers)"
                    .to_owned(),
            )
            .await;
            return;
        }
        match info.backend {
            Backend::Grammers => match RealTg::connect(id, &hash, &info.session_path).await {
                Ok(client) => {
                    let authorized = client.is_authorized().await.unwrap_or(false);
                    if !authorized {
                        let _ = output
                            .send(Message::Delta(Delta::Login(LoginStep::Phone)))
                            .await;
                        let _ = output
                            .send(Message::Delta(Delta::Status(Status::Online)))
                            .await;
                    }
                    let live = client.subscribe();
                    Box::pin(run_worker(client, live, authorized, &mut output)).await;
                }
                Err(error) => {
                    if !tg_app::worker::is_ignored_error(&error) {
                        report_connect_error(&mut output, format!("{error:#}")).await;
                    }
                }
            },
            Backend::Tdlib => match tg_app::td_real::connect(&info, id, &hash).await {
                Ok(client) => match client.login_prompt().await {
                    Ok(Some(step)) => {
                        let _ = output.send(Message::Delta(Delta::Login(step))).await;
                        let _ = output
                            .send(Message::Delta(Delta::Status(Status::Online)))
                            .await;
                        let live = client.subscribe();
                        Box::pin(run_worker(client, live, false, &mut output)).await;
                    }
                    Ok(None) => {
                        let live = client.subscribe();
                        Box::pin(run_worker(client, live, true, &mut output)).await;
                    }
                    Err(error) => {
                        if !tg_app::worker::is_ignored_error(&error) {
                            report_connect_error(&mut output, format!("{error:#}")).await;
                        }
                    }
                },
                Err(error) => {
                    if !tg_app::worker::is_ignored_error(&error) {
                        report_connect_error(&mut output, format!("{error:#}")).await;
                    }
                }
            },
        }
        // Keep the subscription alive until the user starts a new attempt.
        std::future::pending::<()>().await;
    })
    .map(move |message| Message::Connection(attempt, Box::new(message)))
}

/// Report a connection failure on both the status and the login screen.
async fn report_connect_error(output: &mut future_mpsc::Sender<Message>, error: String) {
    let _ = output
        .send(Message::Delta(Delta::Status(Status::Error(error.clone()))))
        .await;
    let _ = output
        .send(Message::Delta(Delta::Login(LoginStep::Failed(error))))
        .await;
}

async fn run_worker<C: tg_app::client::TgClient>(
    client: C,
    live: tokio::sync::broadcast::Receiver<tg_app::client::LiveEvent>,
    authorized: bool,
    output: &mut future_mpsc::Sender<Message>,
) {
    let (action_tx, action_rx) = mpsc::unbounded_channel();
    let (delta_tx, delta_rx) = mpsc::unbounded_channel();
    let mut worker = Worker::new(client, live, action_rx, delta_tx);
    let queued = Arc::new(tokio::sync::Notify::new());
    if output
        .send(Message::Ready {
            sender: Arc::new(action_tx),
            authorized,
            queued: Arc::clone(&queued),
        })
        .await
        .is_ok()
    {
        // The live receiver is already subscribed. An early dialog page can
        // select a chat, so wait until the shell has queued the media policy.
        queued.notified().await;
        tg_app::perf::mark_once("worker_ready");
        // Replacing the subscription drops the worker along with its transport.
        tokio::select! {
            () = worker.run() => {}
            () = forward_deltas(delta_rx, output) => {}
        }
    }
}

/// Window settings honour the configured geometry and 940×600 minimum.
pub fn window_settings(app: &App) -> iced::window::Settings {
    window_from_geometry(app.preferences.window.clone())
}

fn window_from_geometry(geometry: persist::WindowGeometry) -> iced::window::Settings {
    let geometry = geometry.sanitized();
    iced::window::Settings {
        size: iced::Size::new(geometry.width as f32, geometry.height as f32),
        position: iced::window::Position::Specific(iced::Point::new(
            geometry.x as f32,
            geometry.y as f32,
        )),
        min_size: Some(iced::Size::new(940.0, 600.0)),
        maximized: false,
        exit_on_close_request: false,
        ..iced::window::Settings::default()
    }
}

/// Iced theme selector.
pub fn theme(_app: &App) -> iced::Theme {
    Tokens::theme()
}

/// Total size of a directory tree in bytes (0 when missing).
/// Sizes only — file names are never inspected beyond traversal.
fn measure_files_bytes(root: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(metadata) = entry.metadata() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    total
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Run the Iced application with the configured window and subscriptions.
///
/// # Errors
/// Returns a window, renderer or event loop initialization error.
pub fn run() -> iced::Result {
    tg_app::perf::start_clock();
    if std::env::args().any(|arg| arg == "--mem-report") {
        if crate::mem::run().is_err() {
            eprintln!("memory report failed");
        }
        return Ok(());
    }
    crate::console::hide_own_console_window();
    let args: Vec<String> = std::env::args().collect();
    let info = startup::detect(&args);
    let perf_enabled = std::env::var_os("TG_RS_PERF").is_some_and(|value| value == "1");
    let filter = if perf_enabled {
        let configured = std::env::var("RUST_LOG").unwrap_or_else(|_| "warn".into());
        tracing_subscriber::EnvFilter::try_new(format!("{configured},tg_rs::perf=info"))
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,tg_rs::perf=info"))
    } else {
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into())
    };
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
    let preferences = persist::load_preferences();
    let launch = graphics::Launch::configure(&preferences);
    let window = window_from_geometry(preferences.window.clone());
    println!("{}", startup::banner(&info));
    let mode = info.mode;
    iced::application(
        move || App::from_preferences(preferences.clone(), launch),
        update,
        view,
    )
    .subscription(subscription)
    .theme(theme)
    .window(window)
    .title(move |app: &App| {
        let unread = app.state.unread_total;
        let base = if unread == 0 {
            "tg-rs".to_owned()
        } else {
            format!("({unread}) tg-rs")
        };
        match mode {
            Mode::Mock => format!("{base} (Mock)"),
            Mode::Real => base,
        }
    })
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap as StdHashMap;

    #[test]
    fn perf_snapshot_flag_starts_only_for_exact_one() {
        assert!(perf_enabled_value(Some(OsStr::new("1"))));
        assert!(!perf_enabled_value(None));
        assert!(!perf_enabled_value(Some(OsStr::new("0"))));
        assert!(!perf_enabled_value(Some(OsStr::new("true"))));
    }

    #[test]
    fn perf_snapshot_is_due_at_start_and_after_the_interval() {
        let now = Instant::now();
        assert!(perf_snapshot_due(None, now));
        assert!(!perf_snapshot_due(Some(now), now));
        assert!(!perf_snapshot_due(
            Some(now),
            (now + PERF_SNAPSHOT_INTERVAL)
                .checked_sub(Duration::from_secs(1))
                .unwrap()
        ));
        assert!(perf_snapshot_due(Some(now), now + PERF_SNAPSHOT_INTERVAL));
    }

    #[test]
    fn perf_snapshot_counts_only_sizes_and_totals() {
        let mut state = State::new();
        let image = Arc::new(tg_app::model::RasterImage {
            width: 2,
            height: 2,
            rgba: Arc::from(vec![0u8; 16]),
        });
        state.sender_avatars = Arc::new(StdHashMap::from([(1, image)]));
        state.stickers = vec![
            tg_app::model::StickerRef {
                emoji: "a".into(),
                has_preview: true,
                remote_id: "r1".into(),
                width: 1,
                height: 1,
            },
            tg_app::model::StickerRef {
                emoji: "b".into(),
                has_preview: false,
                remote_id: "r2".into(),
                width: 1,
                height: 1,
            },
        ];
        let snapshot = perf_snapshot(&state);
        assert_eq!(snapshot.dialogs, 0);
        assert_eq!(snapshot.history_rows, 0);
        assert_eq!(snapshot.open_rows, 0);
        assert_eq!(snapshot.sender_avatar_entries, 1);
        assert_eq!(snapshot.sender_avatar_bytes, 16);
        assert_eq!(snapshot.chat_avatar_entries, 0);
        assert_eq!(snapshot.chat_avatar_bytes, 0);
        assert_eq!(snapshot.stickers, 2);
    }

    #[test]
    fn panel_order_follows_the_config_and_the_rail_edge() {
        let mut config = LayoutConfig::default();
        assert_eq!(panel_order(&config), ["rail", "sidebar", "chat"]);

        config.panel_order = vec!["chat".into(), "sidebar".into(), "rail".into()];
        assert_eq!(panel_order(&config), ["rail", "chat", "sidebar"]);

        config.rail_side = Side::Right;
        assert_eq!(panel_order(&config), ["chat", "sidebar", "rail"]);

        config.panel_order = vec!["sidebar".into(), "chat".into(), "unknown".into()];
        assert_eq!(panel_order(&config), ["sidebar", "chat", "rail"]);

        config.rail_side = Side::Top;
        assert_eq!(panel_order(&config), ["rail", "sidebar", "chat"]);
    }

    #[test]
    fn typing_expires_after_six_seconds() {
        let start = Instant::now();
        assert!(!typing_expired(Some(start), start + Duration::from_secs(5)));
        assert!(typing_expired(Some(start), start + Duration::from_secs(6)));
        assert!(!typing_expired(None, start));
    }

    #[test]
    fn smoke_waits_for_the_actual_renderer_before_exiting() {
        let mut app = App {
            mode: Mode::Mock,
            smoke: true,
            ..App::default()
        };
        assert_eq!(update(&mut app, Message::SmokeElapsed).units(), 0);
        let _ = update(
            &mut app,
            Message::GraphicsInfo {
                backend: "Dx12".into(),
                adapter: "Test adapter".into(),
            },
        );
        assert!(update(&mut app, Message::SmokeElapsed).units() > 0);
    }

    #[test]
    fn smoke_elapsed_is_ignored_outside_smoke_mode() {
        // Outside `--mock --smoke` the subscription never fires this, and
        // even a stray message must not exit the app.
        let mut app = App::default();
        assert!(!app.smoke);
        let _ = update(&mut app, Message::SmokeElapsed);
    }

    #[test]
    fn informational_notices_do_not_replace_chat_presence() {
        let app = App {
            notice: "Loaded 451 dialogs".into(),
            ..App::default()
        };
        assert_eq!(header_labels(&app.state, None), ("tg-rs", ""));
    }

    #[tokio::test]
    async fn saved_header_omits_status_while_private_chats_keep_it() {
        use tg_app::client::TgClient;
        let mock = MockTg::new();
        let mut state = State::new();
        state.apply(Delta::Chats(mock.chats().await.unwrap()));
        state.apply(Delta::Me(mock.me().await.unwrap().unwrap()));
        for chat in &mut state.chats {
            chat.online = true;
        }
        let saved = state.chats.iter().find(|chat| chat.kind == ChatKind::Saved);
        let peer = state
            .chats
            .iter()
            .find(|chat| chat.kind == ChatKind::Private);

        assert_eq!(header_labels(&state, saved), ("Saved Messages", ""));
        assert_eq!(header_labels(&state, peer), ("Ada Lovelace", "online"));
        state.presence = Some("last seen recently".into());
        assert_eq!(header_labels(&state, saved), ("Saved Messages", ""));
        assert_eq!(header_labels(&state, peer).1, "last seen recently");
        state.typing = Some("Peer".into());
        assert_eq!(header_labels(&state, saved), ("Saved Messages", ""));
        assert_eq!(header_labels(&state, peer).1, "typing");
    }

    #[tokio::test]
    async fn saved_info_does_not_request_a_peer_profile_or_photo() {
        use tg_app::client::TgClient;
        let mock = MockTg::new();
        let mut app = App::default();
        app.state
            .apply(Delta::Me(mock.me().await.unwrap().unwrap()));
        app.state.apply(Delta::Chats(mock.chats().await.unwrap()));
        app.state.apply(Delta::Selected(Some(14)));
        let (tx, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(tx));
        let _ = update(&mut app, Message::Action(UserAction::OpenProfile(14)));
        assert!(app.profile_open);
        assert!(rx.try_recv().is_err());
        let _ = profile_panel(&app, &ThemeTokens::default());
    }

    #[tokio::test]
    async fn drawer_and_sidebar_search_find_the_loaded_saved_chat() {
        use tg_app::client::TgClient;
        let mut app = App::default();
        assert!(saved_messages_action(&app.state).is_none());
        let mock = MockTg::new();
        app.state.apply(Delta::Chats(mock.chats().await.unwrap()));
        app.state
            .apply(Delta::Me(mock.me().await.unwrap().unwrap()));
        let _ = update(&mut app, Message::SearchInput("sAvEd".into()));
        let id = {
            let mut matches = app.state.visible_chat_rows();
            let saved = matches.next().unwrap();
            assert_eq!(saved.kind, ChatKind::Saved);
            assert!(matches.next().is_none());
            saved.id
        };

        let _ = update(&mut app, Message::SearchInput("no matches".into()));
        let (tx, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(tx));
        let _ = update(&mut app, Message::ToggleDrawer);
        let _ = drawer_panel(&app, &ThemeTokens::default());
        let action = saved_messages_action(&app.state).unwrap();
        app.profile_open = true;
        let _ = update(&mut app, action);
        assert!(!app.drawer_open);
        assert!(!app.profile_open);
        assert!(matches!(rx.try_recv(), Ok(UserAction::SelectChat(chat)) if chat == id));
    }

    #[test]
    fn an_expired_session_uses_the_new_workers_phone_prompt() {
        let mut app = App::default();
        app.state.login = LoginStep::LoggedIn;
        app.state.selected = Some(10);
        let _ = update(&mut app, Message::Reconnect);
        let attempt = app.connection_attempt;
        let _ = update(&mut app, Message::Delta(Delta::Login(LoginStep::Phone)));
        assert_eq!(app.connection_attempt, attempt);
        assert_eq!(app.state.login, LoginStep::Phone);
        assert_eq!(app.state.selected, None);
    }

    #[test]
    fn login_proxy_opens_the_editor_and_preserves_phone_on_close() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut app = App {
            mode: Mode::Real,
            backend: Backend::Tdlib,
            actions: Some(Arc::new(tx)),
            login_value: "fixture".into(),
            ..App::default()
        };
        let _ = update(&mut app, Message::OpenSettingsPage(SettingsPage::Proxy));
        assert!(app.settings_open);
        assert!(matches!(rx.try_recv(), Ok(UserAction::RefreshProxies)));
        let _ = view(&app);
        let _ = update(&mut app, Message::ProxyAdd);
        let _ = update(&mut app, Message::ProxyKind(ProxySpecKind::Socks5));
        app.proxy_host = "example.org".into();
        app.proxy_port = "1080".into();
        app.proxy_username = "user".into();
        app.proxy_password = "fixture".into();
        let _ = view(&app);
        let _ = update(&mut app, Message::ProxyAddSubmit);
        assert!(matches!(rx.try_recv(), Ok(UserAction::AddProxy { spec }) if spec.port == 1080));
        assert!(!app.proxy_adding && app.proxy_password.is_empty());
        let _ = update(&mut app, Message::SettingsBack);
        assert!(!app.settings_open);
        assert_eq!(app.login_value, "fixture");
        assert_eq!(app.connection_attempt, 0);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn login_proxy_waits_for_the_worker_and_closes_on_sign_in() {
        let mut app = App {
            mode: Mode::Real,
            backend: Backend::Tdlib,
            ..App::default()
        };
        let _ = update(&mut app, Message::OpenSettingsPage(SettingsPage::Proxy));
        let _ = view(&app);
        let _ = update(&mut app, Message::Delta(Delta::Login(LoginStep::Phone)));
        let (sender, mut rx) = mpsc::unbounded_channel();
        let _ = update(
            &mut app,
            Message::Ready {
                sender: Arc::new(sender),
                authorized: false,
                queued: Arc::new(tokio::sync::Notify::new()),
            },
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(UserAction::SetAutoDownloadMedia(_))
        ));
        assert!(matches!(rx.try_recv(), Ok(UserAction::SetStorageLimit(_))));
        assert!(matches!(rx.try_recv(), Ok(UserAction::RefreshProxies)));
        let _ = update(&mut app, Message::ProxyAdd);
        app.proxy_secret = "fixture".into();
        let _ = update(&mut app, Message::Delta(Delta::Login(LoginStep::LoggedIn)));
        assert!(!app.settings_open && !app.proxy_adding && app.proxy_secret.is_empty());
    }

    #[test]
    fn login_proxy_can_retry_directly_from_a_failed_startup() {
        let mut app = App {
            mode: Mode::Real,
            backend: Backend::Tdlib,
            ..App::default()
        };
        app.state.login = LoginStep::Failed("offline".into());
        let _ = update(&mut app, Message::OpenSettingsPage(SettingsPage::Proxy));
        let _ = view(&app);
        let _ = update(
            &mut app,
            Message::RetryProxyRoute(tg_app::td_real::ProxyRoute::Direct),
        );
        assert!(app.settings_open && app.settings_page == SettingsPage::Proxy);
        assert_eq!(app.proxy_route, tg_app::td_real::ProxyRoute::Direct);
        assert_eq!(app.state.status, Status::Connecting);
        assert_eq!(app.connection_attempt, 1);
    }

    #[test]
    fn closing_a_moved_demo_window_does_not_wait_for_a_preferences_write() {
        let mut app = App {
            mode: Mode::Mock,
            dirty_preferences: true,
            ..App::default()
        };
        let close = update(
            &mut app,
            Message::CloseRequested(iced::window::Id::unique()),
        );
        assert!(close.units() > 0);
        assert!(app.closing_window.is_none());
        assert!(!app.writing_preferences && !app.dirty_preferences);
    }

    #[test]
    fn demo_launch_needs_no_worker_or_login_data_and_can_retry() {
        let command = demo_command().expect("current executable");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [OsStr::new("--mock")]
        );
        let mut app = App {
            mode: Mode::Real,
            ..App::default()
        };
        app.state.login = LoginStep::Failed("offline".into());
        let _ = view(&app);
        assert!(update(&mut app, Message::OpenDemo).units() > 0);
        assert_eq!(update(&mut app, Message::OpenDemo).units(), 0);
        let _ = update(&mut app, Message::DemoStarted(false));
        assert!(app.demo == DemoLaunch::Failed);
        assert!(update(&mut app, Message::OpenDemo).units() > 0);
        assert!(update(&mut app, Message::DemoStarted(true)).units() > 0);
        app.state.login = LoginStep::LoggedIn;
        assert_eq!(update(&mut app, Message::OpenDemo).units(), 0);
    }

    #[test]
    fn retrying_the_proxy_route_reconnects_with_the_selected_route() {
        let mut app = App::default();
        let before = app.proxy_route;
        let attempt = app.connection_attempt;
        let _ = update(&mut app, Message::RetryProxyRoute(before.next()));
        assert_eq!(app.proxy_route, before.next());
        assert_eq!(app.connection_attempt, attempt.wrapping_add(1));
        assert_eq!(app.state.status, Status::Connecting);
    }

    #[test]
    fn retrying_proxy_route_keeps_the_entered_phone_number() {
        let mut app = App::default();
        app.state.login = LoginStep::Phone;
        app.login_value = "fixture".into();
        let _ = update(
            &mut app,
            Message::RetryProxyRoute(tg_app::td_real::ProxyRoute::Socks),
        );
        assert_eq!(app.login_value, "fixture");
        assert_eq!(app.state.login, LoginStep::Phone);
    }

    #[test]
    fn paste_over_selection_distinguishes_text_from_no_insert_and_drops_stale_text() {
        let mut app = App {
            mode: Mode::Mock,
            ..App::default()
        };
        app.state.login = LoginStep::LoggedIn;
        app.state.selected = Some(10);
        app.state.draft = "abcdef".into();
        let _ = update(&mut app, Message::ComposerPaste("abc".into()));
        let epoch = app.paste_epoch;
        assert_eq!(app.state.draft, "abcdef");
        let result = Message::ClipboardText {
            chat: 10,
            epoch,
            text: "abc".into(),
        };
        let _ = update(&mut app, result.clone());
        assert_eq!(app.state.draft, "abc");
        let _ = update(&mut app, Message::ComposerInput("new".into()));
        let _ = update(&mut app, result);
        assert_eq!(app.state.draft, "new");
        let _ = update(&mut app, Message::ComposerPaste("photo.png".into()));
        assert_eq!(app.state.draft, "photo.png");
        let _ = update(&mut app, Message::ComposerPaste("🙂".into()));
        assert_eq!(app.state.draft, "🙂");
        assert!(app.pasted_photo.is_none());
    }

    #[test]
    fn pasted_photo_cancel_releases_unconfirmed_pixels() {
        let mut app = App::default();
        app.state.login = LoginStep::LoggedIn;
        app.state.selected = Some(10);
        let photo = tg_app::paste::Photo::from_rgba(2, 2, vec![123; 16]).expect("photo");
        let weak = Arc::downgrade(&photo.preview);
        let _ = update(
            &mut app,
            Message::ClipboardPhoto {
                chat: 10,
                epoch: 0,
                photo: Ok(Some(photo)),
            },
        );
        assert!(app.pasted_photo.is_some());
        let _ = view(&app);
        let _ = update(&mut app, Message::CancelPaste);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn pasted_photo_needs_confirmation_and_rejects_late_results() {
        let mut app = App::default();
        app.mode = Mode::Mock;
        app.state.login = LoginStep::LoggedIn;
        app.state.selected = Some(10);
        app.state.draft = "keep".into();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        let photo = tg_app::paste::Photo::from_rgba(2, 2, vec![255; 16]).expect("photo");
        let _ = update(&mut app, Message::ComposerPaste("keep".into()));
        let epoch = app.paste_epoch;
        let result = Message::ClipboardPhoto {
            chat: 10,
            epoch,
            photo: Ok(Some(photo)),
        };
        let _ = update(&mut app, result.clone());
        assert!(app.pasted_photo.is_some());
        let _ = update(&mut app, Message::PhotoCaption("discard".into()));
        assert!(rx.try_recv().is_err());
        let _ = update(&mut app, Message::CancelPaste);
        assert_eq!(app.state.draft, "keep");
        assert!(app.pasted_photo.is_none());
        let _ = update(&mut app, Message::ComposerPaste("keep".into()));
        let epoch = app.paste_epoch;
        let photo = tg_app::paste::Photo::from_rgba(2, 2, vec![255; 16]).expect("photo");
        let _ = update(
            &mut app,
            Message::ClipboardPhoto {
                chat: 10,
                epoch,
                photo: Ok(Some(photo)),
            },
        );
        assert!(app.pasted_photo.as_ref().expect("photo").caption.is_empty());
        let _ = update(&mut app, Message::PhotoCaption(" Подпись 📷 ".into()));
        let _ = view(&app);
        app.actions = None;
        let _ = update(&mut app, Message::ConfirmPaste);
        assert_eq!(
            app.pasted_photo.as_ref().expect("offline").caption,
            " Подпись 📷 "
        );
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        let _ = update(&mut app, Message::ConfirmPaste);
        let _ = update(&mut app, Message::ConfirmPaste);
        assert_eq!(app.state.draft, "keep");
        assert!(matches!(
            rx.try_recv(),
            Ok(UserAction::SendPhoto { chat: 10, caption, .. }) if caption == "Подпись 📷"
        ));
        assert!(rx.try_recv().is_err());
        let _ = update(&mut app, Message::ComposerPaste("keep".into()));
        let epoch = app.paste_epoch;
        let _ = update(&mut app, Message::Delta(Delta::Selected(Some(11))));
        let _ = update(&mut app, Message::Delta(Delta::Selected(Some(10))));
        let photo = tg_app::paste::Photo::from_rgba(2, 2, vec![255; 16]).expect("photo");
        let _ = update(
            &mut app,
            Message::ClipboardPhoto {
                chat: 10,
                epoch,
                photo: Ok(Some(photo)),
            },
        );
        assert!(app.pasted_photo.is_none());
        let _ = update(
            &mut app,
            Message::ComposerPaste("https://example.org/image.png".into()),
        );
        assert_eq!(app.state.draft, "https://example.org/image.png");
    }

    #[test]
    fn emoji_insertion_and_chat_switch_restore_each_draft() {
        let mut app = App {
            drafts: BTreeMap::from([(10, "draft".into()), (11, "other chat".into())]),
            ..App::default()
        };
        let _ = update(&mut app, Message::Delta(Delta::Selected(Some(10))));
        let _ = update(
            &mut app,
            Message::Action(UserAction::InsertEmoji("🙂".into())),
        );
        let _ = update(&mut app, Message::Delta(Delta::Selected(Some(11))));
        assert_eq!(app.state.draft, "other chat");
        let _ = update(&mut app, Message::Delta(Delta::Selected(Some(10))));
        assert_eq!(app.state.draft, "draft🙂");
    }

    #[test]
    fn tray_toggle_is_available_only_with_platform_support() {
        let mut app = App {
            mode: Mode::Mock,
            ..App::default()
        };
        let before = app.preferences.show_tray_icon;
        let _ = update(&mut app, Message::ToggleTrayIcon);
        assert_eq!(app.preferences.show_tray_icon != before, cfg!(windows));
        assert_eq!(
            app.state.settings.show_tray_icon,
            app.preferences.show_tray_icon
        );
        assert!(app.tray.is_none());
        let tokens = ThemeTokens::default();
        let _ = settings_notifications_page(&app, &tokens);
        let _ = settings_advanced_page(&app, &tokens);
    }

    #[test]
    #[cfg(windows)]
    fn tray_remains_until_the_window_is_ready_to_close() {
        let mut app = App {
            tray: Some(crate::tray::test_handle()),
            writing_drafts: true,
            ..App::default()
        };
        let id = iced::window::Id::unique();
        let _ = update(&mut app, Message::CloseRequested(id));
        assert!(app.tray.is_some());
        let _ = update(&mut app, Message::DraftSaved(Some("disk error".into())));
        assert!(app.tray.is_some());
        let _ = update(&mut app, Message::CloseRequested(id));
        let _ = update(&mut app, Message::DraftSaved(None));
        assert!(app.tray.is_none());
    }

    #[test]
    fn failed_draft_write_keeps_the_window_open_and_can_retry_on_close() {
        let mut app = App {
            writing_drafts: true,
            ..App::default()
        };
        let id = iced::window::Id::unique();
        let _ = update(&mut app, Message::CloseRequested(id));
        assert_eq!(app.closing_window, Some(id));
        let _ = update(&mut app, Message::DraftSaved(Some("disk error".into())));
        assert!(app.closing_window.is_none());
        assert!(app.dirty_drafts);
        let _ = update(&mut app, Message::CloseRequested(id));
        assert!(app.writing_drafts);
        assert!(app.closing_window.is_some());
        let _ = update(&mut app, Message::DraftSaved(None));
        assert!(app.closing_window.is_none());
    }

    #[test]
    fn a_search_hit_selects_its_chat_and_jumps_to_the_message() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.search_open = true;

        let _ = update(
            &mut app,
            Message::OpenSearchHit {
                chat: 10,
                id: Some(42),
            },
        );

        assert!(!app.search_open);
        assert_eq!(
            rx.try_recv().expect("select chat"),
            UserAction::SelectChat(10)
        );
        assert_eq!(
            rx.try_recv().expect("jump"),
            UserAction::JumpTo { chat: 10, id: 42 }
        );
    }

    #[test]
    fn reaching_the_top_requests_older_history_once() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.selected = Some(10);
        app.state.messages.insert(
            10,
            vec![tg_app::model::Message {
                id: 7,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0,
                text: "old".into(),
                rich_text: None,
                detail: None,
                date: 1,
                outgoing: false,
                state: tg_app::model::SendState::Sent,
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
            }],
        );
        let scroll = Message::FeedScrolled {
            chat: Some(10),
            message_ids: Vec::new(),
            avatar_targets: Vec::new(),
            at_top: true,
            at_bottom: false,
        };
        let _ = update(&mut app, scroll.clone());
        assert_eq!(
            rx.try_recv().expect("older request"),
            UserAction::LoadOlder(10)
        );
        let _ = update(&mut app, scroll);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn reaching_the_bottom_requests_newer_history_once_until_failure() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.selected = Some(10);
        app.state.messages.insert(
            10,
            vec![tg_app::model::Message {
                id: 7,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0,
                text: "new".into(),
                rich_text: None,
                detail: None,
                date: 1,
                outgoing: false,
                state: tg_app::model::SendState::Sent,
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
            }],
        );
        let scroll = Message::FeedScrolled {
            chat: Some(10),
            message_ids: Vec::new(),
            avatar_targets: Vec::new(),
            at_top: false,
            at_bottom: true,
        };

        let _ = update(&mut app, scroll.clone());
        assert_eq!(
            rx.try_recv().expect("newer request"),
            UserAction::LoadNewer(10)
        );
        let _ = update(&mut app, scroll.clone());
        assert!(rx.try_recv().is_err());

        // A failed page clears the latch so the next bottom hit can retry.
        let _ = update(
            &mut app,
            Message::Delta(Delta::PageLoadFailed { chat_id: 10 }),
        );
        let _ = update(&mut app, scroll);
        assert_eq!(
            rx.try_recv().expect("newer retry"),
            UserAction::LoadNewer(10)
        );
    }

    #[test]
    fn a_stale_feed_scroll_for_another_chat_is_ignored() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.selected = Some(10);
        app.state.messages.insert(
            11,
            vec![tg_app::model::Message {
                id: 3,
                chat_id: 11,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0,
                text: "old".into(),
                rich_text: None,
                detail: None,
                date: 1,
                outgoing: false,
                state: tg_app::model::SendState::Sent,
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
            }],
        );

        let _ = update(
            &mut app,
            Message::FeedScrolled {
                chat: Some(11),
                message_ids: vec![3],
                avatar_targets: Vec::new(),
                at_top: true,
                at_bottom: false,
            },
        );

        assert!(rx.try_recv().is_err());
        assert_eq!(app.older_request, None);
    }

    #[test]
    fn forward_mode_collects_targets_until_confirmed() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.selected = Some(10);

        let _ = update(&mut app, Message::StartForward { chat: 10, id: 7 });
        assert_eq!(
            app.forwarding.as_ref().map(|f| (f.from, f.id)),
            Some((10, 7))
        );

        // Clicks toggle targets instead of forwarding immediately.
        let _ = update(&mut app, Message::Action(UserAction::SelectChat(20)));
        let _ = update(&mut app, Message::Action(UserAction::SelectChat(30)));
        assert!(rx.try_recv().is_err(), "nothing sent before confirming");
        assert_eq!(app.state.selected, Some(10));
        assert_eq!(
            app.forwarding.as_ref().map(|f| f.targets.clone()),
            Some(vec![20, 30])
        );

        // Clicking a selected target again removes it; the source chat
        // can never be a target.
        let _ = update(&mut app, Message::Action(UserAction::SelectChat(20)));
        let _ = update(&mut app, Message::Action(UserAction::SelectChat(10)));
        assert_eq!(
            app.forwarding.as_ref().map(|f| f.targets.clone()),
            Some(vec![30])
        );

        let _ = update(&mut app, Message::ConfirmForward);
        assert_eq!(
            rx.try_recv().expect("forward"),
            UserAction::Forward {
                from: 10,
                ids: vec![7],
                to: 30
            }
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(app.forwarding, None);

        let _ = update(&mut app, Message::StartForward { chat: 10, id: 7 });
        let _ = update(&mut app, Message::CancelForward);
        assert_eq!(app.forwarding, None);
    }

    #[test]
    fn theme_toggle_flips_preference_and_settings() {
        let mut app = App::default();
        let before = app.preferences.theme;
        let _ = update(&mut app, Message::ToggleTheme);
        assert_ne!(app.preferences.theme, before);
        assert_eq!(app.state.settings.theme, app.preferences.theme);
        assert!(app.dirty_preferences);
        // Restore the dark default for later tests on this thread.
        let _ = update(&mut app, Message::ToggleTheme);
        assert_eq!(app.preferences.theme, before);
    }

    #[test]
    fn graphics_fallback_keeps_startup_preferences_editable() {
        use persist::{GraphicsApi, RendererPref};
        let prefs = Preferences {
            renderer: RendererPref::Wgpu,
            graphics_api: GraphicsApi::Vulkan,
            ..Preferences::default()
        };
        let launch = graphics::resolve(prefs.renderer, prefs.graphics_api, None, false, true);
        let mut app = App::from_preferences(prefs.clone(), launch);
        app.mode = Mode::Mock;
        let _ = update(
            &mut app,
            Message::GraphicsInfo {
                backend: "tiny-skia".into(),
                adapter: "CPU".into(),
            },
        );
        assert_eq!(app.preferences, prefs);
        assert_eq!(app.state.settings.graphics_api, GraphicsApi::Vulkan);
        assert!(app.notice.contains("tiny-skia"));
        assert!(!app.dirty_preferences);
        let _ = update(
            &mut app,
            Message::OpenSettingsPage(SettingsPage::Performance),
        );
        let _ = settings_panel(&app, &ThemeTokens::default());
        let _ = update(&mut app, Message::SetGraphicsApi(GraphicsApi::Gl));
        assert_eq!(app.preferences.graphics_api, GraphicsApi::Gl);
        assert_eq!(app.graphics.renderer(), "tiny-skia");
    }

    #[test]
    fn graphics_selections_keep_the_active_adapter_until_restart() {
        use persist::{GraphicsApi, RendererPref};
        let mut app = App {
            mode: Mode::Mock,
            ..App::default()
        };
        let _ = update(
            &mut app,
            Message::OpenSettingsPage(SettingsPage::Performance),
        );
        let _ = update(
            &mut app,
            Message::GraphicsInfo {
                backend: "Vulkan".into(),
                adapter: "Test adapter".into(),
            },
        );
        let _ = update(&mut app, Message::SetRenderer(RendererPref::Wgpu));
        let _ = update(&mut app, Message::SetGraphicsApi(GraphicsApi::Gl));
        assert_eq!(app.preferences.graphics_api, GraphicsApi::Gl);
        assert_eq!(app.state.settings.graphics_api, GraphicsApi::Gl);
        let _ = settings_panel(&app, &ThemeTokens::default());
        let _ = update(&mut app, Message::SetRenderer(RendererPref::TinySkia));
        let _ = update(&mut app, Message::SetGraphicsApi(GraphicsApi::Auto));
        assert_eq!(app.preferences.graphics_api, GraphicsApi::Gl);
        assert_eq!(app.graphics.renderer(), "wgpu · Vulkan");
        assert_eq!(app.graphics.adapter, "Test adapter");
        let _ = update(&mut app, Message::SettingsBack);
        assert_eq!(app.settings_page, SettingsPage::Root);
    }

    #[test]
    fn settings_pages_navigate_and_build() {
        let tokens = ThemeTokens::default();
        let mut app = App::default();
        for page in [
            SettingsPage::Root,
            SettingsPage::Chat,
            SettingsPage::Notifications,
            SettingsPage::Advanced,
            SettingsPage::Proxy,
        ] {
            app.settings_page = page;
            let _ = settings_panel(&app, &tokens);
        }
        app.settings_page = SettingsPage::Root;
        let _ = update(&mut app, Message::OpenSettingsPage(SettingsPage::Advanced));
        assert_eq!(app.settings_page, SettingsPage::Advanced);
        let _ = update(&mut app, Message::SettingsBack);
        assert_eq!(app.settings_page, SettingsPage::Root);
        let _ = update(&mut app, Message::ToggleSettings);
        assert!(app.settings_open);
        assert_eq!(app.settings_page, SettingsPage::Root, "open resets to root");
    }

    #[test]
    fn folders_page_builds_and_edit_opens_it() {
        let tokens = ThemeTokens::default();
        let mut app = App {
            settings_page: SettingsPage::Folders,
            ..App::default()
        };
        let _ = settings_panel(&app, &tokens);
        let _ = update(&mut app, Message::EditFolders);
        assert!(app.settings_open);
        assert_eq!(app.settings_page, SettingsPage::Folders);

        // Validation: empty and overlong titles rejected, valid builds.
        assert!(build_folder_spec(&app).is_err());
        app.folder_form_title = "TooLongNameHere".into();
        assert!(build_folder_spec(&app).is_err(), "12-char TDLib limit");
        app.folder_form_title = "Work".into();
        app.folder_flags[3] = true;
        app.folder_pinned = vec![42];
        let spec = build_folder_spec(&app).expect("valid folder spec");
        assert_eq!(spec.title, "Work");
        assert!(spec.include_groups);
        assert_eq!(spec.pinned_chat_ids, vec![42]);
        assert_ne!(spec.icon_name, "");
    }

    #[test]
    fn proxy_form_validation_and_spec_building() {
        assert_eq!(parse_proxy_port("1443"), Some(1443));
        assert_eq!(parse_proxy_port(" 1080 "), Some(1080));
        assert_eq!(parse_proxy_port("0"), None);
        assert_eq!(parse_proxy_port("65536"), None);
        assert_eq!(parse_proxy_port("abc"), None);

        let mut app = App::default();
        assert!(build_proxy_spec(&app).is_err(), "empty host rejected");
        app.proxy_host = "127.0.0.1".into();
        app.proxy_port = "1443".into();
        assert!(build_proxy_spec(&app).is_err(), "empty secret rejected");
        app.proxy_secret = "zz".into();
        assert!(build_proxy_spec(&app).is_err(), "non-hex secret rejected");
        app.proxy_secret = "aabbcc".into();
        assert!(build_proxy_spec(&app).is_err());
        app.proxy_secret = "ab".repeat(16);
        let spec = build_proxy_spec(&app).expect("valid mtproto spec");
        assert_eq!(spec.host, "127.0.0.1");
        assert_eq!(spec.port, 1443);
        app.proxy_kind = ProxySpecKind::Socks5;
        app.proxy_username = "u".into();
        let spec = build_proxy_spec(&app).expect("valid socks spec");
        assert_eq!(spec.username, "u");
        app.proxy_kind = ProxySpecKind::Http;
        for invalid in [
            "https://host",
            "bad host",
            "user@proxy",
            "1.2.3.999",
            "host:80",
            "-bad",
        ] {
            app.proxy_host = invalid.into();
            assert!(build_proxy_spec(&app).is_err(), "{invalid}");
        }
        app.proxy_host = "[::1]".into();
        assert_eq!(build_proxy_spec(&app).unwrap().host, "::1");
    }

    #[test]
    fn proxy_link_preview_opens_and_escape_clears_the_form() {
        let mut app = App::default();
        app.state.login = LoginStep::LoggedIn;
        let url = format!(
            "tg://proxy?server=example.org&port=443&secret={}",
            "cd".repeat(16)
        );
        let _ = update(&mut app, Message::OpenUrl(crate::message::ProxyInput(url)));
        assert!(app.settings_open && app.proxy_invite);
        assert_eq!(app.proxy_kind, ProxySpecKind::Mtproto);
        assert_eq!(app.proxy_secret.len(), 32);
        let _ = view(&app);
        let _ = update(
            &mut app,
            pressed(
                keyboard::Key::Named(keyboard::key::Named::Escape),
                keyboard::Modifiers::NONE,
            ),
        );
        assert!(!app.settings_open && !app.proxy_invite);
        assert!(app.proxy_secret.is_empty() && app.proxy_host.is_empty());
    }

    #[test]
    fn proxy_editor_cancel_clears_credentials_and_save_targets_selected_id() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut app = App {
            actions: Some(Arc::new(tx)),
            settings_open: true,
            settings_page: SettingsPage::Proxy,
            ..App::default()
        };
        app.state.proxies.push(tg_app::model::ProxyInfo {
            id: 8,
            kind: "HTTP".into(),
            host: "example.org".into(),
            port: 80,
            enabled: false,
            check: tg_app::model::ProxyCheck::Checking,
        });
        let _ = update(&mut app, Message::ProxyEdit(8));
        assert_eq!(app.proxy_kind, ProxySpecKind::Http);
        app.proxy_password = "temporary".into();
        let _ = update(&mut app, Message::ProxyCancel);
        assert!(app.proxy_password.is_empty() && rx.try_recv().is_err());
        let _ = update(&mut app, Message::ProxyEdit(8));
        app.proxy_port = "8080".into();
        let _ = update(&mut app, Message::ProxyAddSubmit);
        assert!(
            matches!(rx.try_recv(),Ok(UserAction::EditProxy {id:8,spec,keep_auth:true}) if spec.port==8080)
        );
    }

    #[test]
    fn settings_changes_update_state_and_are_persisted() {
        let mut app = App::default();
        let _ = update(&mut app, Message::SetFontPercent(500));
        assert_eq!(app.preferences.font_percent, 150);
        assert_eq!(app.state.settings.font_percent, 150);

        let before = app.preferences.send_by_enter;
        let _ = update(&mut app, Message::ToggleSendByEnter);
        assert_eq!(app.preferences.send_by_enter, !before);
        assert_eq!(app.state.settings.send_by_enter, !before);

        let counters = app.preferences.show_unread_count;
        let _ = update(&mut app, Message::ToggleUnreadCount);
        assert_eq!(app.preferences.show_unread_count, !counters);
        assert_eq!(app.state.settings.show_unread_count, !counters);

        let auto_download = app.preferences.auto_download_media;
        let _ = update(&mut app, Message::ToggleAutoDownloadMedia);
        assert_eq!(app.preferences.auto_download_media, !auto_download);
        assert_eq!(app.state.settings.auto_download_media, !auto_download);

        let views = app.preferences.show_views;
        let _ = update(&mut app, Message::ToggleShowViews);
        assert_eq!(app.preferences.show_views, !views);
        assert_eq!(app.state.settings.show_views, !views);

        let avatars = app.preferences.show_sender_avatars;
        let _ = update(&mut app, Message::ToggleSenderAvatars);
        assert_eq!(app.preferences.show_sender_avatars, !avatars);
        assert_eq!(app.state.settings.show_sender_avatars, !avatars);

        let storage = app.preferences.storage_limit;
        let _ = update(&mut app, Message::CycleStorageLimit);
        assert_eq!(app.preferences.storage_limit, storage.next());
        assert_eq!(app.state.settings.storage_limit, storage.next());

        let _ = update(&mut app, Message::SetRenderer(persist::RendererPref::Wgpu));
        assert_eq!(app.preferences.renderer, persist::RendererPref::Wgpu);
        assert_eq!(app.state.settings.renderer, app.preferences.renderer);
    }

    #[tokio::test]
    async fn initial_download_preferences_are_queued_before_authorized_bootstrap() {
        for authorized in [true, false] {
            let mut app = App::default();
            app.preferences.auto_download_media = false;
            let (sender, mut rx) = mpsc::unbounded_channel();
            let queued = Arc::new(tokio::sync::Notify::new());
            let _ = update(
                &mut app,
                Message::Ready {
                    sender: Arc::new(sender),
                    authorized,
                    queued: queued.clone(),
                },
            );
            tokio::time::timeout(Duration::from_secs(1), queued.notified())
                .await
                .expect("startup released");
            assert!(matches!(
                rx.try_recv(),
                Ok(UserAction::SetAutoDownloadMedia(false))
            ));
            assert!(matches!(rx.try_recv(), Ok(UserAction::SetStorageLimit(_))));
            if authorized {
                assert!(matches!(rx.try_recv(), Ok(UserAction::Bootstrap)));
            }
            assert!(rx.try_recv().is_err());
        }
    }

    #[tokio::test]
    async fn early_dialog_page_waits_for_the_saved_media_policy() {
        use iced::futures::StreamExt;
        use tg_app::client::{LiveEvent, TgClient};
        let mock = MockTg::new();
        let live = mock.subscribe();
        mock.emit(LiveEvent::DialogPage(mock.chats().await.expect("dialogs")));
        let (mut output, mut input) = future_mpsc::channel(64);
        let mut app = App::default();
        app.preferences.auto_download_media = false;
        let check = async {
            let ready = input.next().await.expect("ready");
            assert!(matches!(ready, Message::Ready { .. }));
            assert!(
                input.try_recv().is_err(),
                "worker ran before startup preferences"
            );
            let _ = update(&mut app, ready);
            let mut loaded = false;
            while let Some(message) = input.next().await {
                if matches!(message, Message::Delta(Delta::ChatsAppend(_))) {
                    assert!(loaded, "live dialog page overtook bootstrap");
                    return;
                }
                loaded |= matches!(message, Message::Delta(Delta::Loading(false)));
            }
            panic!("lost early dialog page");
        };
        tokio::select! {
            biased;
            () = run_worker(mock, live, true, &mut output) => panic!("worker stopped"),
            () = check => {},
            () = tokio::time::sleep(Duration::from_secs(2)) => panic!("startup timed out"),
        }
    }

    #[test]
    fn sticker_tab_forwards_window_and_manual_request_without_sending_a_sticker() {
        let mut app = App::default();
        app.state.selected = Some(10);
        app.state.settings.auto_download_media = false;
        let (sender, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(sender));
        let _ = update(&mut app, Message::Delta(Delta::EmojiToggle));
        let _ = update(
            &mut app,
            Message::SelectEmojiTab(composer::EmojiTab::Stickers),
        );
        let _ = update(&mut app, Message::Action(UserAction::StickerWindow(10)));
        let _ = update(
            &mut app,
            Message::SelectEmojiTab(composer::EmojiTab::Stickers),
        );
        let _ = update(&mut app, Message::Action(UserAction::LoadStickerPreviews));
        let _ = update(&mut app, Message::SelectEmojiTab(composer::EmojiTab::Emoji));
        let _ = update(&mut app, Message::Action(UserAction::StickerWindow(20)));
        for action in [
            UserAction::StickerWindow(0),
            UserAction::StickerWindow(10),
            UserAction::LoadStickerPreviews,
            UserAction::LeaveStickers,
        ] {
            assert_eq!(rx.try_recv().expect("action"), action);
        }
        assert!(rx.try_recv().is_err());
        assert!(app.state.emoji_open);
    }

    #[test]
    fn picker_closes_on_selection_without_resizing_the_feed_or_erasing_input() {
        let mut app = App::default();
        app.state.selected = Some(10);
        app.state.draft = "draft".into();
        let revision = app.feed_revision;
        let _ = update(&mut app, Message::Delta(Delta::EmojiToggle));
        let _ = update(
            &mut app,
            Message::SelectEmojiTab(composer::EmojiTab::Stickers),
        );
        assert!(app.state.emoji_open);
        assert_eq!(app.state.draft, "draft");
        assert_eq!(app.feed_revision, revision);
        let _ = update(&mut app, Message::Delta(Delta::Selected(Some(11))));
        assert!(!app.state.emoji_open);
    }

    #[test]
    fn emoji_tab_selection_and_edit_notice() {
        let mut app = App::default();
        assert_eq!(app.emoji_tab, composer::EmojiTab::Emoji);
        let _ = update(
            &mut app,
            Message::SelectEmojiTab(composer::EmojiTab::Stickers),
        );
        assert_eq!(app.emoji_tab, composer::EmojiTab::Stickers);
        app.emoji_close();
        assert_eq!(app.emoji_tab, composer::EmojiTab::Emoji);

        app.notice.clear();
        let _ = update(&mut app, Message::EditFolders);
        assert!(app.settings_open, "rail Edit opens the folders page");
        assert_eq!(app.settings_page, SettingsPage::Folders);
        assert!(app.notice.is_empty(), "no more not-available notice");
    }

    #[test]
    fn chat_menu_builds_as_dark_vertical_panel() {
        let tokens = ThemeTokens::default();
        let _ = chat_menu(10, false, false, false, &tokens);
        let _ = chat_menu(10, true, true, true, &tokens);
    }

    #[test]
    fn panels_are_mutually_exclusive() {
        // Opening one panel must close the others to prevent overlapping controls.
        let mut app = App::default();
        let _ = update(&mut app, Message::ToggleSettings);
        assert!(app.settings_open);
        let _ = update(&mut app, Message::ToggleDrawer);
        assert!(app.drawer_open);
        assert!(!app.settings_open, "drawer opening closes settings");

        let _ = update(&mut app, Message::ToggleSettings);
        assert!(app.settings_open);
        assert!(!app.drawer_open, "settings opening closes drawer");

        app.menu = Some(ContextTarget::Chat(10));
        let _ = update(&mut app, Message::OpenMenu(ContextTarget::Chat(10)));
        assert!(!app.settings_open, "chat menu opening closes settings");
        assert!(app.menu.is_some());

        let _ = update(&mut app, Message::ToggleAbout);
        assert!(app.about_open);
        assert!(app.menu.is_none(), "about opening closes the chat menu");
        assert!(!app.settings_open);
    }

    #[test]
    fn silent_login_failure_releases_submit_and_keeps_prompt() {
        let mut app = App::default();
        app.state.login = LoginStep::Code {
            hint: String::new(),
        };
        app.login_pending = true;
        let _ = update(&mut app, Message::Delta(Delta::LoginIdle));
        assert!(!app.login_pending);
        assert!(app.login_error.is_none());
        assert!(matches!(app.state.login, LoginStep::Code { .. }));
    }

    #[test]
    fn confirm_modal_arms_and_cancels_without_action() {
        let mut app = App::default();
        let _ = update(&mut app, Message::ConfirmClearHistory { chat: 5 });
        assert_eq!(app.confirm, Some(ConfirmAction::ClearHistory(5)));
        let _ = update(&mut app, Message::ConfirmNo);
        assert!(app.confirm.is_none());
        let _ = update(&mut app, Message::ConfirmDeleteChat { chat: 7 });
        assert_eq!(app.confirm, Some(ConfirmAction::DeleteChat(7)));
        let escape = Message::KeyEvent(keyboard::Event::KeyPressed {
            modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            modifiers: keyboard::Modifiers::NONE,
            text: None,
            repeat: false,
        });
        let _ = update(&mut app, escape);
        assert!(app.confirm.is_none(), "Esc cancels the confirm modal");
    }

    #[test]
    fn pinned_bar_visibility_follows_selection_and_dismissal() {
        assert!(pinned_bar_visible(Some(1), Some(1), Some(9), None));
        assert!(!pinned_bar_visible(Some(2), Some(1), Some(9), None));
        assert!(!pinned_bar_visible(Some(1), Some(1), Some(9), Some((1, 9))));
        assert!(pinned_bar_visible(Some(1), Some(1), Some(9), Some((1, 8))));
        assert!(!pinned_bar_visible(None, Some(1), Some(9), None));
        assert!(!pinned_bar_visible(Some(1), None, None, None));
    }

    #[tokio::test]
    async fn profile_fields_are_selectable_read_only_and_scoped_to_the_peer() {
        use tg_app::client::TgClient;
        let mock = MockTg::new();
        let mut app = App::default();
        app.state.chats = mock.chats().await.unwrap();
        app.state.selected = Some(11);
        let _ = update(&mut app, Message::Action(UserAction::OpenProfile(11)));
        let mut profile = mock.profile(11).await.unwrap();
        profile.bio = "Привет\nhttps://example.org".into();
        let _ = update(&mut app, Message::Delta(Delta::Profile(Some(profile))));
        assert!(!profile_peer_actions(&app.state));
        let _ = update(
            &mut app,
            Message::ProfileSelect(11, 3, text_editor::Action::SelectAll),
        );
        let _ = update(
            &mut app,
            Message::ProfileSelect(
                11,
                3,
                text_editor::Action::Edit(text_editor::Edit::Backspace),
            ),
        );
        assert_eq!(
            app.profile_fields[3].selection().as_deref(),
            Some("Привет\nhttps://example.org")
        );
        let _ = update(&mut app, Message::CloseProfile);
        assert!(app.profile_fields.is_empty());
        app.state.selected = Some(10);
        let _ = update(&mut app, Message::Action(UserAction::OpenProfile(10)));
        let _ = update(
            &mut app,
            Message::Delta(Delta::Profile(Some(mock.profile(10).await.unwrap()))),
        );
        assert!(profile_peer_actions(&app.state));
        let _ = update(
            &mut app,
            Message::ProfileSelect(11, 0, text_editor::Action::SelectAll),
        );
        assert!(app.profile_fields[0].selection().is_none());
    }

    #[tokio::test]
    async fn open_profile_picks_up_only_its_own_delayed_photo() {
        use tg_app::{client::TgClient, AvatarTarget};
        let mock = MockTg::new();
        let mut app = App::default();
        app.state.chats = mock.chats().await.unwrap();
        let (first, second) = (app.state.chats[0].id, app.state.chats[1].id);
        let (tx, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(tx));
        app.state.selected = Some(second);
        app.state.profile = Some(mock.profile(second).await.unwrap());
        let _ = update(&mut app, Message::Action(UserAction::OpenProfile(second)));
        assert!(profile_photo(&app.state).is_none());
        assert!(
            std::iter::from_fn(|| rx.try_recv().ok()).any(|action| matches!(action,
            UserAction::RequestAvatars(targets) if targets == [AvatarTarget::Chat(second)]))
        );
        let deliver = |app: &mut App, id| {
            let image = Arc::new(tg_app::model::RasterImage {
                width: 8,
                height: 8,
                rgba: Arc::from([255; 256]),
            });
            let _ = update(
                app,
                Message::Delta(Delta::AvatarReady {
                    target: AvatarTarget::Chat(id),
                    image: Arc::clone(&image),
                }),
            );
            crate::avatar::handle(&image)
        };
        deliver(&mut app, first);
        assert!(profile_photo(&app.state).is_none());
        let expected = deliver(&mut app, second);
        assert!(app.profile_open);
        assert_eq!(profile_photo(&app.state), Some(expected));
        app.state.selected = Some(first);
        assert!(profile_photo(&app.state).is_none());
    }

    #[test]
    fn profile_panel_builds_and_open_close_toggles_the_dock() {
        // CloseProfile and Escape both dismiss the profile dock.
        let tokens = ThemeTokens::default();
        let mut state = State::new();
        state.selected = Some(10);
        let mut app = App {
            profile_open: true,
            state,
            ..App::default()
        };
        let _ = profile_panel(&app, &tokens);
        app.state.profile = Some(tg_app::delta::Profile {
            chat_id: 10,
            name: "Peer Ten".into(),
            username: "@peer10".into(),
            phone: String::new(),
            bio: "hello".into(),
            initials: "PT".into(),
            color: 0,
            online: true,
            blocked: false,
        });
        let _ = profile_panel(&app, &tokens);
        let _ = update(&mut app, Message::CloseProfile);
        assert!(!app.profile_open, "CloseProfile hides the dock");
        let _ = update(&mut app, Message::Action(UserAction::OpenProfile(10)));
        assert!(app.profile_open, "OpenProfile shows the dock");
        let _ = update(&mut app, Message::Action(UserAction::SelectChat(11)));
        assert!(!app.profile_open, "switching chats closes the dock");
    }

    #[test]
    fn drawer_toggles_and_actions_close_it() {
        let mut app = App::default();
        assert!(!app.drawer_open);
        let _ = update(&mut app, Message::ToggleDrawer);
        assert!(app.drawer_open);
        let _ = update(&mut app, Message::DrawerAction(UserAction::SelectFolder(0)));
        assert!(!app.drawer_open);
        // Settings from the drawer also closes it.
        let _ = update(&mut app, Message::ToggleDrawer);
        assert!(app.drawer_open);
        let _ = update(&mut app, Message::ToggleSettings);
        assert!(!app.drawer_open);
        assert!(app.settings_open);
    }

    #[test]
    fn reaction_picker_opens_targets_and_closes_on_choice() {
        let mut app = App {
            menu: Some(ContextTarget::Message { chat: 10, id: 7 }),
            ..App::default()
        };
        let _ = update(&mut app, Message::OpenReactionPicker { chat: 10, id: 7 });
        assert_eq!(app.reaction_picker, Some((10, 7)));
        assert!(app.menu.is_none(), "picker replaces the context menu");

        // Panel builds both while loading and once options arrive.
        let tokens = ThemeTokens::default();
        let _ = reaction_picker_panel(&app, &tokens);
        app.state.reaction_options = Some((10, 7, vec!["👍".into(), "❤️".into()]));
        let _ = reaction_picker_panel(&app, &tokens);

        // Choosing clears the picker via the generic Action path.
        let _ = update(
            &mut app,
            Message::Action(UserAction::React {
                chat: 10,
                id: 7,
                emoji: "❤️".into(),
            }),
        );
        assert!(app.reaction_picker.is_none());

        // Close button path.
        let _ = update(&mut app, Message::OpenReactionPicker { chat: 10, id: 7 });
        let _ = update(&mut app, Message::CloseReactionPicker);
        assert!(app.reaction_picker.is_none());
    }

    #[test]
    fn qr_login_renders_and_polls_for_confirmation() {
        // QR raster encodes: dark finder modules on a light quiet zone.
        let raster = qr_raster("tg://login?token=mock-token").expect("qr encodes");
        assert!(raster.width >= 200 && raster.height >= 200);
        assert_eq!(
            raster.rgba.len(),
            (raster.width * raster.height * 4) as usize
        );
        assert_eq!(raster.rgba[0], 255, "quiet-zone corner is light");
        let dark_pixels = (0..raster.rgba.len())
            .step_by(4)
            .filter(|i| raster.rgba[*i] == 0)
            .count();
        assert!(
            dark_pixels > 1000,
            "finder+data modules are dark: {dark_pixels}"
        );

        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.login = LoginStep::QrCode("tg://login?token=mock-token".into());
        let _ = login_view(&app);

        // The QrCode delta arms the confirmation poll exactly once.
        let _ = update(
            &mut app,
            Message::Delta(Delta::Login(LoginStep::QrCode(
                "tg://login?token=mock-token".into(),
            ))),
        );
        assert_eq!(
            rx.try_recv().expect("qr wait sent"),
            UserAction::LoginQrWait
        );

        // Back to phone login goes through Logout (pending-session reset).
        let _ = update(&mut app, Message::Action(UserAction::Logout));
        assert_eq!(rx.try_recv().expect("logout sent"), UserAction::Logout);
    }

    #[test]
    fn about_panel_toggles_and_stores_sizes() {
        let mut app = App::default();
        assert!(!app.about_open);
        let _ = update(&mut app, Message::ToggleAbout);
        assert!(app.about_open);
        assert!(!app.settings_open);
        let tokens = ThemeTokens::default();
        let _ = about_panel(&app, &tokens);
        let _ = update(
            &mut app,
            Message::AboutSizes {
                db: 1024,
                files: 2048,
            },
        );
        assert_eq!(app.about_db_bytes, Some(1024));
        assert_eq!(app.about_files_bytes, Some(2048));
        let _ = about_panel(&app, &tokens);
        // Opening Settings closes About (mutually exclusive panels).
        let _ = update(&mut app, Message::ToggleSettings);
        assert!(!app.about_open);
    }

    fn pressed(key: keyboard::Key, modifiers: keyboard::Modifiers) -> Message {
        Message::KeyEvent(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            key,
            modifiers,
            text: None,
            repeat: false,
        })
    }
    #[test]
    fn escape_closes_every_panel_and_arrow_up_is_scoped() {
        let escape = || {
            pressed(
                keyboard::Key::Named(keyboard::key::Named::Escape),
                keyboard::Modifiers::NONE,
            )
        };

        // Esc closes drawer/about too (audit gap found in FINISH-1 item 9).
        let mut emoji_state = State::new();
        emoji_state.emoji_open = true;
        let mut app = App {
            drawer_open: true,
            about_open: true,
            settings_open: true,
            search_open: true,
            state: emoji_state,
            ..App::default()
        };
        let _ = update(&mut app, escape());
        assert!(!app.drawer_open);
        assert!(!app.about_open);
        assert!(!app.settings_open);
        assert!(!app.search_open);
        assert!(!app.state.emoji_open);

        // ArrowUp edits the last message only in the logged-in main view
        // with the search panel closed.
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        let up = || {
            pressed(
                keyboard::Key::Named(keyboard::key::Named::ArrowUp),
                keyboard::Modifiers::NONE,
            )
        };
        let _ = update(&mut app, up());
        assert!(rx.try_recv().is_err(), "logged out: no EditLast");

        app.state.login = LoginStep::LoggedIn;
        app.search_open = true;
        let _ = update(&mut app, up());
        assert!(rx.try_recv().is_err(), "search open: no EditLast");

        app.search_open = false;
        let _ = update(&mut app, up());
        assert_eq!(rx.try_recv().expect("EditLast"), UserAction::EditLast);
    }

    #[test]
    fn start_minimized_opt_in_is_exact_one_and_fires_once() {
        assert!(start_minimized_from(Some("1")));
        assert!(start_minimized_from(Some(" 1 ")));
        assert!(!start_minimized_from(None));
        assert!(!start_minimized_from(Some("true")));
        assert!(!start_minimized_from(Some("0")));

        let mut app = App {
            start_minimized: true,
            ..App::default()
        };
        let _ = update(&mut app, Message::Delta(Delta::Login(LoginStep::LoggedIn)));
        assert!(app.start_minimized_sent);
        // A later relogin does not re-minimize in the same process.
        app.state.apply(Delta::Login(LoginStep::Phone));
        let _ = update(&mut app, Message::Delta(Delta::Login(LoginStep::LoggedIn)));
        assert!(app.start_minimized_sent);
    }

    #[test]
    fn text_selection_overlay_is_read_only() {
        use iced::widget::text_editor::Edit;
        let mut app = App {
            menu: Some(ContextTarget::Message { chat: 10, id: 7 }),
            ..App::default()
        };
        let _ = update(
            &mut app,
            Message::OpenTextSelection {
                chat: 10,
                id: 7,
                text: "hello world".into(),
            },
        );
        assert!(app.menu.is_none());
        let tokens = ThemeTokens::default();
        let _ = text_selection_panel(&app, &tokens);

        // Mutating edits are dropped; selection actions pass through.
        let _ = update(
            &mut app,
            Message::TextSelectionAction(text_editor::Action::Edit(Edit::Insert('x'))),
        );
        let _ = update(
            &mut app,
            Message::TextSelectionAction(text_editor::Action::Edit(Edit::Backspace)),
        );
        let _ = update(
            &mut app,
            Message::TextSelectionAction(text_editor::Action::SelectAll),
        );
        let (_, _, content) = app.text_selection.as_ref().expect("overlay open");
        assert_eq!(content.text(), "hello world");

        let _ = update(&mut app, Message::CloseTextSelection);
        assert!(app.text_selection.is_none());
    }

    #[test]
    fn a_resize_is_persisted_before_the_window_closes() {
        let mut app = App {
            writing_drafts: true,
            ..App::default()
        };
        let id = iced::window::Id::unique();
        let _ = update(&mut app, Message::Resized(iced::Size::new(1280.0, 800.0)));
        assert_eq!(app.preferences.window.width, 1280);
        assert_eq!(app.preferences.window.height, 800);
        assert!(app.dirty_preferences);
        let _ = update(&mut app, Message::CloseRequested(id));
        assert_eq!(app.closing_window, Some(id));
        assert!(!app.dirty_preferences);
        let _ = update(&mut app, Message::DraftSaved(None));
        assert!(app.closing_window.is_none());
    }

    #[test]
    fn closing_the_popup_invalidates_late_results_and_keeps_reply_and_draft() {
        let mut app = App::default();
        app.state.selected = Some(10);
        app.state.draft = "draft".into();
        app.profile_open = true;
        let target = ContextTarget::Message { chat: 10, id: 42 };
        let _ = update(&mut app, Message::OpenMenu(target));
        let request = app.popup.request;
        let _ = update(&mut app, Message::CloseMenu);
        let _ = update(&mut app, Message::OpenMenu(target));
        let _ = update(
            &mut app,
            Message::Delta(Delta::MenuReactions {
                request,
                emojis: vec!["👍".into()],
            }),
        );
        assert!(app.popup.emojis.is_none());
        assert_eq!(app.state.draft, "draft");
        assert!(app.profile_open);
    }

    #[test]
    fn delete_is_sent_only_after_confirmation_for_that_chat_and_message() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.selected = Some(10);
        let target = ContextTarget::Message { chat: 10, id: 42 };
        let confirmed = UserAction::Delete {
            chat: 10,
            id: 42,
            revoke: true,
        };
        let _ = update(&mut app, Message::OpenMenu(target));
        let _ = update(&mut app, Message::Action(confirmed.clone()));
        assert!(rx.try_recv().is_err());
        let _ = update(&mut app, Message::ConfirmDelete { chat: 10, id: 42 });
        let _ = update(
            &mut app,
            Message::Action(UserAction::Delete {
                chat: 11,
                id: 42,
                revoke: true,
            }),
        );
        assert!(rx.try_recv().is_err());
        let _ = update(&mut app, Message::Action(confirmed.clone()));
        assert_eq!(rx.try_recv().expect("confirmed deletion"), confirmed);
        assert_eq!(app.menu, None);
    }

    #[test]
    fn message_menu_closes_after_reply_and_copy_actions() {
        let target = ContextTarget::Message { chat: 10, id: 42 };
        let mut app = App {
            menu: Some(target),
            ..App::default()
        };
        let _ = update(
            &mut app,
            Message::Action(UserAction::Reply { chat: 10, id: 42 }),
        );
        assert_eq!(app.menu, None);

        app.menu = Some(target);
        let _ = update(&mut app, Message::Copy("message".into()));
        assert_eq!(app.menu, None);
    }

    #[test]
    fn photo_zoom_steps_clamp_at_fit_and_maximum() {
        assert_eq!(zoom_in(1.0), 1.25);
        assert_eq!(zoom_in(3.9), MAX_PHOTO_ZOOM);
        assert_eq!(zoom_out(1.25), 1.0);
        assert_eq!(zoom_out(1.0), 1.0);
        assert_eq!(zoom_percent(1.0), 100);
        assert_eq!(zoom_percent(1.25), 125);
    }

    #[test]
    fn photo_zoom_messages_update_and_reset_the_viewer() {
        let mut app = App::default();
        app.state.messages.insert(
            10,
            vec![tg_app::model::Message {
                id: 42,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0,
                text: String::new(),
                rich_text: None,
                detail: None,
                date: 0,
                outgoing: false,
                state: tg_app::model::SendState::Sent,
                reply: None,
                media: Some(MediaKind::Photo),
                media_dimensions: Some((800, 600)),
                media_path: Some("preview.png".into()),
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                media_duration: 0,
                author_signature: String::new(),
                reactions: Vec::new(),
            }],
        );

        let _ = update(&mut app, Message::OpenPhoto { chat: 10, id: 42 });
        assert_eq!(app.photo_viewer.as_ref().map(|v| v.zoom), Some(1.0));

        let _ = update(&mut app, Message::PhotoZoomIn);
        assert_eq!(app.photo_viewer.as_ref().map(|v| v.zoom), Some(1.25));
        let _ = update(&mut app, Message::PhotoZoomIn);
        let _ = update(&mut app, Message::PhotoZoomOut);
        assert_eq!(app.photo_viewer.as_ref().map(|v| v.zoom), Some(1.25));
        let _ = update(&mut app, Message::PhotoZoomReset);
        assert_eq!(app.photo_viewer.as_ref().map(|v| v.zoom), Some(1.0));

        // Zooming with no viewer open is a no-op.
        let _ = update(&mut app, Message::ClosePhoto);
        let _ = update(&mut app, Message::PhotoZoomIn);
        assert!(app.photo_viewer.is_none());
    }

    #[test]
    fn opening_a_photo_requests_full_resolution_and_ignores_stale_completion() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.messages.insert(
            10,
            vec![tg_app::model::Message {
                id: 42,
                chat_id: 10,
                sender_id: 2,
                sender_name: "Ada".into(),
                sender_color: 0,
                text: String::new(),
                rich_text: None,
                detail: None,
                date: 0,
                outgoing: false,
                state: tg_app::model::SendState::Sent,
                reply: None,
                media: Some(MediaKind::Photo),
                media_dimensions: Some((800, 600)),
                media_path: Some("preview.png".into()),
                media_image: None,
                edited: false,
                random_id: 0,
                views: 0,
                media_duration: 0,
                author_signature: String::new(),
                reactions: Vec::new(),
            }],
        );

        let _ = update(&mut app, Message::OpenPhoto { chat: 10, id: 42 });
        assert!(app.photo_viewer.is_some());
        assert_eq!(
            rx.try_recv().expect("full photo request"),
            UserAction::RequestFullPhoto {
                chat: 10,
                message_id: 42,
            }
        );

        let _ = update(&mut app, Message::ClosePhoto);
        let _ = update(
            &mut app,
            Message::Delta(Delta::FullPhotoReady {
                chat_id: 10,
                message_id: 42,
                image: Arc::new(tg_app::model::RasterImage {
                    width: 1,
                    height: 1,
                    rgba: Arc::<[u8]>::from([0, 0, 0, 0]),
                }),
            }),
        );
        assert!(app.photo_viewer.is_none());
    }

    #[test]
    fn an_edit_cannot_replace_the_unsent_draft() {
        let mut app = App::default();
        app.state.selected = Some(10);
        app.drafts = BTreeMap::from([(10, "unsent".into())]);
        let _ = update(&mut app, Message::Delta(Delta::Editing(Some(42))));
        let _ = update(&mut app, Message::ComposerInput("modified message".into()));
        assert_eq!(app.drafts[&10], "unsent");
        let _ = update(&mut app, Message::Delta(Delta::Editing(None)));
        assert_eq!(app.state.draft, "unsent");
    }

    #[test]
    fn bad_code_keeps_the_code_prompt_and_allows_a_new_submission() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.login = LoginStep::Code {
            hint: "code".into(),
        };
        for code in ["wrong", "correct"] {
            let _ = update(&mut app, Message::LoginInput(code.into()));
            let _ = update(&mut app, Message::LoginSubmit);
            let _ = update(&mut app, Message::LoginSubmit);
            assert_eq!(
                rx.try_recv().expect("code submitted"),
                UserAction::LoginCode(code.into())
            );
            assert!(rx.try_recv().is_err());
            let _ = update(
                &mut app,
                Message::Delta(Delta::LoginError("invalid code".into())),
            );
            assert!(matches!(app.state.login, LoginStep::Code { .. }));
        }
    }

    #[test]
    fn retry_starts_a_new_connection_and_ignores_the_previous_worker() {
        let mut app = App::default();
        app.state.status = Status::Error("connection failed".into());
        let attempt = app.connection_attempt;
        let _ = update(&mut app, Message::Reconnect);
        assert_ne!(app.connection_attempt, attempt);
        let _ = update(
            &mut app,
            Message::Connection(
                attempt,
                Box::new(Message::Delta(Delta::Login(LoginStep::LoggedIn))),
            ),
        );
        assert_eq!(app.state.status, Status::Connecting);
        assert_eq!(app.state.login, LoginStep::Phone);
    }

    #[test]
    fn finishing_a_send_clears_only_the_selected_chats_saved_draft() {
        let mut app = App::default();
        let (actions, _rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        app.state.selected = Some(10);
        app.state.draft = "sent text".into();
        app.drafts = BTreeMap::from([(10, "sent text".into()), (11, "keep".into())]);
        let _ = update(
            &mut app,
            Message::Action(UserAction::Send {
                chat: 10,
                text: "sent text".into(),
                reply_to: None,
            }),
        );
        assert!(!app.drafts.contains_key(&10));
        assert_eq!(app.drafts[&11], "keep");
    }

    #[test]
    fn a_stale_search_timer_cannot_send_an_outdated_query() {
        let mut app = App::default();
        let (actions, mut rx) = mpsc::unbounded_channel();
        app.actions = Some(Arc::new(actions));
        let _ = update(&mut app, Message::SearchInput("a".into()));
        let _ = update(&mut app, Message::SearchInput("ab".into()));
        let _ = update(
            &mut app,
            Message::CommitSearch {
                query: "a".into(),
                epoch: 1,
            },
        );
        let _ = update(
            &mut app,
            Message::CommitSearch {
                query: "ab".into(),
                epoch: 2,
            },
        );
        assert_eq!(
            rx.try_recv().expect("latest search"),
            UserAction::SetQuery {
                query: "ab".into(),
                epoch: 2,
            }
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn clearing_cached_sticker_images_rebuilds_the_feed() {
        let mut app = App::default();
        app.state.selected = Some(10);
        let initial = app.feed_revision;
        let _ = update(&mut app, Message::Delta(Delta::CacheCleared));
        assert_ne!(app.feed_revision, initial);
    }

    #[test]
    fn sidebar_avatar_does_not_rebuild_a_different_chat() {
        let mut app = App::default();
        app.state.selected = Some(10);
        let initial = app.feed_revision;
        for id in [11, 10] {
            let _ = update(
                &mut app,
                Message::Delta(Delta::AvatarReady {
                    target: tg_app::AvatarTarget::Chat(id),
                    image: Arc::new(tg_app::model::RasterImage {
                        width: 1,
                        height: 1,
                        rgba: Arc::from([0, 0, 0, 255]),
                    }),
                }),
            );
            assert_eq!(app.feed_revision != initial, id == 10);
        }
    }

    #[test]
    fn only_changes_to_the_open_history_invalidate_the_feed() {
        let mut app = App::default();
        app.state.selected = Some(10);
        let initial = app.feed_revision;
        let _ = update(&mut app, Message::Delta(Delta::Typing(Some("Ada".into()))));
        let _ = update(
            &mut app,
            Message::Delta(Delta::Messages {
                chat_id: 11,
                messages: Vec::new(),
                prepend: false,
            }),
        );
        assert_eq!(app.feed_revision, initial);
        let _ = update(
            &mut app,
            Message::Delta(Delta::Messages {
                chat_id: 10,
                messages: Vec::new(),
                prepend: false,
            }),
        );
        assert_ne!(app.feed_revision, initial);
    }

    #[test]
    fn window_never_starts_maximized_or_below_minimum() {
        let app = App::default();
        let settings = window_settings(&app);
        assert!(!settings.maximized);
        assert_eq!(settings.min_size.map(|size| size.width), Some(940.0));
    }

    #[test]
    fn login_screen_is_shown_before_logged_in() {
        let app = App::default();
        assert!(matches!(app.state.login, LoginStep::Phone));
    }
}
