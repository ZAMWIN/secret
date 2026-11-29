//! Iced application: state, update, view, subscription and window settings.
//!
//! This module wires the Tokio worker (ADR 0005) to the shell. It is the only
//! place that owns an action sender; views never touch a channel directly.

use std::sync::Arc;
use std::time::Duration;

use iced::futures::{SinkExt, Stream};
use iced::widget::{button, column, container, row, text, text_input};
use iced::{keyboard, time, Element, Fill, Subscription, Task};
use tg_app::delta::{Delta, LoginStep};
use tg_app::layout_config::LayoutConfig;
use tg_app::mock::MockTg;
use tg_app::persist::{self, Preferences};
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
}

impl Default for App {
    fn default() -> Self {
        let config_path = persist::data_dir().join("config.toml");
        Self {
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

/// Handle one UI message.
pub fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Ready(sender) => {
            app.actions = Some(sender);
            send(app, UserAction::Bootstrap);
            Task::none()
        }
        Message::Delta(delta) => {
            refresh_cache(app, &delta);
            if let Delta::Toast(text) = &delta {
                app.notice = text.clone();
            }
            app.state.apply(delta);
            Task::none()
        }
        Message::Action(action) => {
            if matches!(action, UserAction::Send { .. }) {
                app.state.apply(Delta::Draft(String::new()));
                app.state.apply(Delta::Reply(None));
            }
            send(app, action);
            Task::none()
        }
        Message::ComposerInput(text) => {
            app.state.apply(Delta::Draft(text));
            send(app, UserAction::SetTyping);
            Task::none()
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
    let width = 480u32;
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
        send(app, UserAction::CancelReply);
        return Task::none();
    }
    if modifiers.control()
        && matches!(key, keyboard::Key::Character(ref name) if name.eq_ignore_ascii_case("f"))
    {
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
    let center = match app.state.selected {
        Some(_) => feed::view(
            &app.state,
            &app.cache,
            480,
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
    let chat = column![
        header,
        container(center).height(Fill),
        menu(app, &tokens),
        composer::view(&app.state),
    ];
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
        button(text("Search").size(12).color(tokens.muted))
            .on_press(Message::Action(UserAction::SetQuery(String::new())))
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

fn worker_stream() -> impl Stream<Item = Message> {
    iced::stream::channel(64, async |mut output| {
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let mock = MockTg::new();
        let mut worker = Worker::new(mock.clone(), mock.subscribe(), action_rx, delta_tx);
        let _ = output.send(Message::Ready(Arc::new(action_tx))).await;
        tokio::spawn(async move {
            worker.run().await;
        });
        while let Some(delta) = delta_rx.recv().await {
            let _ = output.send(Message::Delta(delta)).await;
        }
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
    let title = if std::env::args().any(|arg| arg == "--login") {
        "tg-rs (Sign in)".to_owned()
    } else {
        "tg-rs (Mock)".to_owned()
    };
    iced::application(new, update, view)
        .subscription(subscription)
        .theme(theme)
        .window(window_settings(&new()))
        .title(move |_app: &App| title.clone())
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
