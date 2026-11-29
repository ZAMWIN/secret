//! Messages flowing through the Iced application.
//!
//! `Message::Action` is the only write path to the worker; `Message::Delta`
//! is the only read path from it. Everything else is local UI state.

use std::sync::Arc;

use iced::keyboard;
use tg_app::{Delta, UserAction};
use tokio::sync::mpsc;

/// Target of an open context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextTarget {
    Chat(i64),
    Message(i64),
}

/// Application message.
#[derive(Debug, Clone)]
pub enum Message {
    /// The worker subscription is live.
    Ready(Arc<mpsc::UnboundedSender<UserAction>>),
    /// An incremental state change from the worker.
    Delta(Delta),
    /// Forward an intent to the single writer.
    Action(UserAction),
    /// Composer text changed locally.
    ComposerInput(String),
    /// Search field changed; debounced before `CommitSearch`.
    SearchInput(String),
    /// Debounce timer fired.
    CommitSearch,
    /// Shared login field changed.
    LoginInput(String),
    /// Submit the current login step.
    LoginSubmit,
    /// Copy text to the system clipboard.
    Copy(String),
    /// Raw keyboard event for global shortcuts.
    KeyEvent(keyboard::Event),
    /// Open a context menu for a row or bubble.
    OpenMenu(ContextTarget),
    /// Dismiss any open menu or overlay.
    CloseMenu,
    /// Toggle the in-chat search panel.
    ToggleSearch,
    /// Scroll the feed to the newest message.
    ScrollBottom,
    /// Feed viewport moved; carries offset and viewport height.
    Scrolled(f32, f32),
    /// Periodic tick used to expire typing indicators.
    Tick,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_cloneable_for_tasks() {
        let message = Message::Action(UserAction::ToggleEmoji);
        let clone = message.clone();
        assert!(matches!(clone, Message::Action(UserAction::ToggleEmoji)));
    }
}
