//! Iced application: state, update, view, subscription and window settings.
//!
//! This module wires the Tokio worker (ADR 0005) to the shell. It is the only
//! place that owns an action sender; views never touch a channel directly.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use iced::futures::channel::mpsc as future_mpsc;
use iced::futures::{SinkExt, Stream};
use iced::widget::{button, column, container, row, text, text_input};
use iced::{keyboard, time, Element, Fill, Subscription, Task};
use tg_app::delta::{Delta, LoginStep, Status};
use tg_app::layout_config::LayoutConfig;
use tg_app::mock::MockTg;
use tg_app::persist::{self, Preferences};
use tg_app::real::RealTg;
use tg_app::startup::{self, Mode};
use tg_app::state::State;
use tg_app::{UserAction, Worker};
use tokio::sync::mpsc;

use crate::composer;
use crate::feed::{self, FeedCache};
use crate::message::{ContextTarget, Message};
use crate::rail;
use crate::sidebar;
use crate::theme::{ThemeTokens, ThemeTokens as Tokens};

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
    /// Cached bubble heights.
    pub cache: FeedCache,
    /// Current feed scroll offset and viewport height.
    pub scroll: (f32, f32),
    /// Shared login input.
    pub login_value: String,
    /// Open context menu target.
    pub menu: Option<ContextTarget>,
    /// Last visible short status.
    pub notice: String,
    /// Which adapter is active, used by the window title.
    pub mode: Mode,
    /// Per-chat drafts restored from disk.
    pub drafts: BTreeMap<i64, String>,
    /// Whether the in-chat search panel is open.
    pub search_open: bool,
}

impl Default for App {
    fn default() -> Self {
        let config_path = persist::data_dir().join("config.toml");
        let args: Vec<String> = std::env::args().collect();
        Self {
            mode: startup::detect(&args).mode,
            drafts: persist::load_drafts(),
            search_open: false,
            state: State::new(),
            actions: None,
            config: LayoutConfig::load(&config_path),
            preferences: persist::load_preferences(),
            cache: FeedCache::default(),
            scroll: (0.0, 600.0),
            login_value: String::new(),
            menu: None,
            notice: String::new(),
        }
    }
}

/// Create the application and ask the worker to bootstrap.
pub fn new() -> App {
    App::default()
}

impl App {
    fn emoji_close(&mut self) {
        self.state.emoji_open = false;
    }
}

/// Persist the active draft off the UI thread.
fn save_draft(app: &mut App) -> Task<Message> {
    if let Some(id) = app.state.selected {
        app.drafts.insert(id, app.state.draft.clone());
    }
    let drafts = app.drafts.clone();
    Task::perform(
        async move {
            let _ = tokio::task::spawn_blocking(move || persist::save_drafts(&drafts)).await;
        },
        |_| Message::Tick,
    )
}

/// Handle one UI message.
pub fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Ready(sender) => {
            app.actions = Some(sender);
            Task::none()
        }
        Message::Delta(delta) => {
            refresh_cache(app, &delta);
            if let Delta::Toast(text) = &delta {
                app.notice = text.clone();
                eprintln!("tg-rs: {text}");
            }
            if let Delta::Status(Status::Error(text)) = &delta {
                eprintln!("tg-rs: status: {text}");
            }
            if let Delta::Login(LoginStep::Failed(text)) = &delta {
                eprintln!("tg-rs: login: {text}");
            }
            if let Delta::Unread(total) = &delta {
                crate::taskbar::set_overlay(*total);
            }
            if let Delta::Selected(Some(id)) = &delta {
                let draft = app.drafts.get(id).cloned().unwrap_or_default();
                app.state.apply(Delta::Draft(draft));
            }
            app.state.apply(delta);
            Task::none()
        }
        Message::Action(action) => {
            let mut task = Task::none();
            if let UserAction::Send { .. } = &action {
                task = save_draft(app);
                app.state.apply(Delta::Draft(String::new()));
                app.state.apply(Delta::Reply(None));
            }
            if matches!(action, UserAction::SelectChat(_)) {
                app.emoji_close();
                app.search_open = false;
            }
            send(app, action);
            task
        }
        Message::ComposerInput(text) => {
            app.state.apply(Delta::Draft(text));
            let task = save_draft(app);
            send(app, UserAction::SetTyping);
            task
        }
        Message::SearchInput(query) => {
            app.state.apply(Delta::Query(query));
            Task::perform(tokio::time::sleep(Duration::from_millis(300)), |_| {
                Message::CommitSearch
            })
        }
        Message::CommitSearch => {
            let query = app.state.query.clone();
            send(app, UserAction::SetQuery(query));
            Task::none()
        }
        Message::LoginInput(value) => {
            app.login_value = value;
            Task::none()
        }
        Message::LoginSubmit => {
            let value = app.login_value.clone();
            let action = match app.state.login {
                LoginStep::Phone => UserAction::LoginPhone(value),
                LoginStep::Code { .. } => UserAction::LoginCode(value),
                LoginStep::Password { .. } => UserAction::LoginPassword(value),
                _ => return Task::none(),
            };
            app.login_value.clear();
            send(app, action);
            Task::none()
        }
        Message::Copy(text) => Task::perform(
            async move {
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(mut clipboard) = arboard::Clipboard::new() {
                        let _ = clipboard.set_text(text);
                    }
                })
                .await;
            },
            |_| Message::Action(UserAction::Copy(0)),
        ),
        Message::KeyEvent(event) => key_event(app, event),
        Message::OpenMenu(target) => {
            app.menu = Some(target);
            Task::none()
        }
        Message::CloseMenu => {
            app.menu = None;
            app.emoji_close();
            app.search_open = false;
            Task::none()
        }
        Message::ToggleSearch => {
            app.search_open = !app.search_open;
            app.emoji_close();
            Task::none()
        }
        Message::ScrollBottom => {
            if let Some(id) = app.state.open_messages().last().map(|message| message.id) {
                send(app, UserAction::JumpTo(id));
            }
            Task::none()
        }
        Message::Scrolled(offset, viewport) => {
            app.scroll = (offset, viewport);
            Task::none()
        }
        Message::Tick => Task::none(),
    }
}

fn send(app: &App, action: UserAction) {
    if let Some(sender) = &app.actions {
        let _ = sender.send(action);
    }
}

fn refresh_cache(app: &mut App, delta: &Delta) {
    let width = app
        .preferences
        .window
        .width
        .saturating_sub(u32::from(app.config.rail_width))
        .saturating_sub(u32::from(app.config.sidebar_width))
        .max(480);
    let scale = app.preferences.font_percent;
    match delta {
        Delta::Messages { messages, .. } => {
            for message in messages {
                app.cache.remember(message, width, scale);
            }
        }
        Delta::MessageUpsert(message) => app.cache.remember(message, width, scale),
        _ => {}
    }
}

fn key_event(app: &mut App, event: keyboard::Event) -> Task<Message> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return Task::none();
    };
    if matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) {
        app.menu = None;
        app.emoji_close();
        app.search_open = false;
        send(app, UserAction::CancelReply);
        return Task::none();
    }
    if modifiers.control()
        && matches!(key, keyboard::Key::Character(ref name) if name.eq_ignore_ascii_case("f"))
    {
        app.search_open = true;
        app.emoji_close();
        return Task::none();
    }
    if matches!(key, keyboard::Key::Named(keyboard::key::Named::ArrowUp))
        && app.state.draft.is_empty()
    {
        send(app, UserAction::EditLast);
    }
    Task::none()
}

/// Render the login screens or the main shell.
pub fn view(app: &App) -> Element<'_, Message> {
    if !matches!(app.state.login, LoginStep::LoggedIn) {
        return login_view(app);
    }
    let tokens = ThemeTokens::default();
    let header = header(app, &tokens);
    let chat_width = app
        .preferences
        .window
        .width
        .saturating_sub(u32::from(app.config.rail_width))
        .saturating_sub(u32::from(app.config.sidebar_width))
        .max(480);
    let center = match app.state.selected {
        Some(_) => feed::view(
            &app.state,
            &app.cache,
            chat_width,
            app.preferences.font_percent,
            app.scroll.0,
            app.scroll.1,
        ),
        None => container(
            text("Select a chat to start messaging")
                .size(14)
                .color(tokens.text),
        )
        .center_x(Fill)
        .center_y(Fill)
        .into(),
    };
    let mut chat = column![header];
    if !matches!(app.state.status, Status::Online) {
        chat = chat.push(status_banner(app, &tokens));
    }
    if app.search_open {
        chat = chat.push(search_panel(app, &tokens));
    }
    chat = chat
        .push(container(center).height(Fill))
        .push(menu(app, &tokens))
        .push(composer::view(&app.state));
    container(row![
        rail::view(&app.state, &app.config),
        sidebar::view(&app.state, &app.config),
        container(chat)
            .width(Fill)
            .height(Fill)
            .style(Tokens::panel(tokens.chat_bg)),
    ])
    .width(Fill)
    .height(Fill)
    .style(Tokens::panel(tokens.window_bg))
    .into()
}

fn status_banner<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let label = match &app.state.status {
        Status::Error(text) => format!("Offline: {text}"),
        Status::Offline => "Offline — retrying".to_owned(),
        Status::Connecting => "Connecting…".to_owned(),
        Status::Online => String::new(),
    };
    row![
        text(crate::sidebar::ellipsis(&label, 90))
            .size(12)
            .color(tokens.danger),
        button(text("Retry").size(12).color(tokens.text))
            .on_press(Message::Action(UserAction::Bootstrap))
            .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
    ]
    .padding([4, 10])
    .into()
}

fn search_panel<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    row![
        text_input("Search in chat", &app.state.query)
            .on_input(Message::SearchInput)
            .width(Fill),
        button(text("✕").size(12).color(tokens.muted))
            .on_press(Message::ToggleSearch)
            .style(Tokens::flat_button(tokens.header_bg, tokens.muted)),
    ]
    .padding([4, 10])
    .spacing(6)
    .into()
}

fn header<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let title = app
        .state
        .selected
        .and_then(|id| app.state.chats.iter().find(|chat| chat.id == id))
        .map(|chat| chat.title.clone())
        .unwrap_or_else(|| "tg-rs".to_owned());
    let presence = if app.state.typing.is_some() {
        "typing...".to_owned()
    } else if app.state.presence.is_some() {
        app.state.presence.clone().unwrap_or_default()
    } else if app
        .state
        .selected
        .and_then(|id| app.state.chats.iter().find(|chat| chat.id == id))
        .is_some_and(|chat| chat.online)
    {
        "online".to_owned()
    } else {
        app.notice.clone()
    };
    let badge = if app.state.unread_total == 0 {
        String::new()
    } else {
        format!("({}) tg-rs", app.state.unread_total)
    };
    let name = if badge.is_empty() {
        title
    } else {
        format!("{badge} — {title}")
    };
    let mut bar = row![
        button(text(name).size(15).color(tokens.text))
            .on_press(Message::Action(UserAction::OpenProfile(
                app.state.selected.unwrap_or(0)
            )))
            .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
        text(presence).size(11).color(tokens.muted),
    ]
    .spacing(10)
    .padding([0, 12]);
    bar = bar.push(
        button(crate::icons::icon("search", 20))
            .on_press(Message::ToggleSearch)
            .style(Tokens::flat_button(tokens.header_bg, tokens.muted)),
    );
    bar = bar.push(
        button(text("⋮").size(16).color(tokens.text))
            .on_press(Message::OpenMenu(ContextTarget::Chat(
                app.state.selected.unwrap_or(0),
            )))
            .style(Tokens::flat_button(tokens.header_bg, tokens.text)),
    );
    container(bar)
        .height(u32::from(app.config.header_height))
        .style(Tokens::panel(tokens.header_bg))
        .into()
}

fn menu<'a>(app: &'a App, tokens: &ThemeTokens) -> Element<'a, Message> {
    let Some(target) = app.menu else {
        return container(text("")).into();
    };
    let close = Message::CloseMenu;
    let mut actions: Vec<Element<'a, Message>> = Vec::new();
    match target {
        ContextTarget::Message(id) => {
            actions.push(
                button(text("Reply"))
                    .on_press(Message::Action(UserAction::Reply(id)))
                    .into(),
            );
            actions.push(
                button(text("Copy"))
                    .on_press(Message::Action(UserAction::Copy(id)))
                    .into(),
            );
            actions.push(
                button(text("Edit"))
                    .on_press(Message::Action(UserAction::BeginEdit(id)))
                    .into(),
            );
            actions.push(
                button(text("Delete"))
                    .on_press(Message::Action(UserAction::Delete { id, revoke: true }))
                    .into(),
            );
        }
        ContextTarget::Chat(id) => {
            actions.push(
                button(text("Profile"))
                    .on_press(Message::Action(UserAction::OpenProfile(id)))
                    .into(),
            );
            actions.push(
                button(text("Pin"))
                    .on_press(Message::Action(UserAction::Pin {
                        chat: id,
                        pin: true,
                    }))
                    .into(),
            );
            actions.push(
                button(text("Archive"))
                    .on_press(Message::Action(UserAction::Archive {
                        chat: id,
                        archive: true,
                    }))
                    .into(),
            );
        }
    }
    actions.push(button(text("Close")).on_press(close).into());
    container(row(actions).spacing(6).wrap())
        .padding(6)
        .style(Tokens::panel(tokens.header_bg))
        .into()
}

fn login_view(app: &App) -> Element<'_, Message> {
    let tokens = ThemeTokens::default();
    let (title, placeholder) = match app.state.login {
        LoginStep::Phone => ("Sign in", "Phone number"),
        LoginStep::Code { .. } => ("Enter code", "Code"),
        LoginStep::Password { .. } => ("Two-factor authentication", "Password"),
        LoginStep::Failed(ref reason) => ("Sign in failed", reason.as_str()),
        LoginStep::LoggedIn => ("Sign in", "Phone number"),
    };
    let field = text_input(placeholder, &app.login_value)
        .on_input(Message::LoginInput)
        .on_submit(Message::LoginSubmit)
        .padding(10)
        .width(300);
    container(
        column![
            text(title).size(22).color(tokens.text),
            field,
            button(text("Continue"))
                .on_press(Message::LoginSubmit)
                .style(Tokens::flat_button(tokens.accent, tokens.text)),
        ]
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
pub fn subscription(_app: &App) -> Subscription<Message> {
    Subscription::batch([
        Subscription::run(worker_stream),
        keyboard::listen().map(Message::KeyEvent),
        time::every(Duration::from_secs(5)).map(|_| Message::Tick),
    ])
}

async fn forward_deltas(
    mut deltas: mpsc::UnboundedReceiver<Delta>,
    output: &mut future_mpsc::Sender<Message>,
) {
    while let Some(delta) = deltas.recv().await {
        let _ = output.send(Message::Delta(delta)).await;
    }
}

fn worker_stream() -> impl Stream<Item = Message> {
    iced::stream::channel(64, async |mut output| {
        let args: Vec<String> = std::env::args().collect();
        let info = startup::detect(&args);
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, delta_rx) = mpsc::unbounded_channel();
        let api_id = std::env::var("TG_API_ID")
            .ok()
            .and_then(|value| value.parse::<i32>().ok());
        let api_hash = std::env::var("TG_API_HASH")
            .ok()
            .filter(|value| !value.is_empty());

        if info.mode == Mode::Real {
            if let (Some(id), Some(hash)) = (api_id, api_hash) {
                match RealTg::connect(id, &hash, &info.session_path).await {
                    Ok(real) => {
                        let live = real.subscribe();
                        let mut worker = Worker::new(real, live, action_rx, delta_tx);
                        let _ = output.send(Message::Ready(Arc::new(action_tx))).await;
                        let _ = output.send(Message::Action(UserAction::Bootstrap)).await;
                        tokio::spawn(async move {
                            worker.run().await;
                        });
                        forward_deltas(delta_rx, &mut output).await;
                        return;
                    }
                    Err(error) => {
                        let _ = output.send(Message::Ready(Arc::new(action_tx))).await;
                        let _ = output
                            .send(Message::Delta(Delta::Status(Status::Error(format!(
                                "Connection failed: {error:#}; retry from the header"
                            )))))
                            .await;
                        let _ = output
                            .send(Message::Delta(Delta::Login(LoginStep::Failed(format!(
                                "{error:#}"
                            )))))
                            .await;
                        // Stay alive with the offline fixture so the banner
                        // and retry controls remain usable; no mutations reach
                        // Telegram in this state.
                        let mock = MockTg::new();
                        let mut worker =
                            Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
                        tokio::spawn(async move {
                            worker.run().await;
                        });
                        forward_deltas(delta_rx, &mut output).await;
                        return;
                    }
                }
            }
            let _ = output.send(Message::Ready(Arc::new(action_tx))).await;
            let _ = output
                .send(Message::Delta(Delta::Status(Status::Error(
                    "TG_API_ID / TG_API_HASH are missing; set them in .env".into(),
                ))))
                .await;
            let _ = output
                .send(Message::Delta(Delta::Login(LoginStep::Phone)))
                .await;
            forward_deltas(delta_rx, &mut output).await;
            return;
        }

        let mock = MockTg::new();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        let _ = output.send(Message::Ready(Arc::new(action_tx))).await;
        let _ = output.send(Message::Action(UserAction::Bootstrap)).await;
        tokio::spawn(async move {
            worker.run().await;
        });
        forward_deltas(delta_rx, &mut output).await;
    })
}

/// Window settings honour the configured geometry and 940×600 minimum.
pub fn window_settings(app: &App) -> iced::window::Settings {
    let geometry = app.preferences.window.clone().sanitized();
    iced::window::Settings {
        size: iced::Size::new(geometry.width as f32, geometry.height as f32),
        position: iced::window::Position::Specific(iced::Point::new(
            geometry.x as f32,
            geometry.y as f32,
        )),
        min_size: Some(iced::Size::new(940.0, 600.0)),
        maximized: false,
        ..iced::window::Settings::default()
    }
}

/// Iced theme selector.
pub fn theme(_app: &App) -> iced::Theme {
    Tokens::theme()
}

/// Run the Iced application with the configured window and subscriptions.
pub fn run() -> iced::Result {
    if std::env::args().any(|arg| arg == "--mem-report") {
        if let Err(error) = crate::mem::run() {
            eprintln!("memory report: {error:#}");
        }
        return Ok(());
    }
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .try_init();
    let args: Vec<String> = std::env::args().collect();
    let info = startup::detect(&args);
    println!("{}", startup::banner(&info));
    let mode = info.mode;
    iced::application(new, update, view)
        .subscription(subscription)
        .theme(theme)
        .window(window_settings(&new()))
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
