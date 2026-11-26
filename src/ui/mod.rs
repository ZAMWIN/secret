//! UI layer. Slint. Renders AppState snapshot, emits UserAction.
//! No async and no network calls are allowed here.

/// Events emitted by the protocol layer towards the UI.
#[derive(Debug)]
pub enum AppEvent {
    /// The dialog cache changed.
    DialogsChanged,
    /// A new message arrived in the open chat.
    NewMessage,
}

/// Actions emitted by the UI towards the application layer.
#[derive(Debug)]
pub enum UserAction {
    /// The user opened a chat.
    OpenChat(i64),
    /// The user sent a plain-text message.
    SendText(i64, String),
}

#[cfg(test)]
mod tests {
    use super::{AppEvent, UserAction};

    #[test]
    fn event_types_are_compiled() {
        let _event = AppEvent::DialogsChanged;
        let _action = UserAction::OpenChat(1);
    }
}
