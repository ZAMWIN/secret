//! UI layer. Slint renders a snapshot and emits actions; no async and no
//! network calls happen here. Callbacks only push into a std mpsc channel.

use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

/// Plain dialog snapshot carried over the channel to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogData {
    /// Chat title shown in the dialog list.
    pub title: String,
    /// Number of unread messages.
    pub unread: i32,
    /// Message previews shown in the right-hand pane.
    pub messages: Vec<String>,
}

/// Events emitted by the application layer towards the UI.
#[derive(Debug)]
pub enum AppEvent {
    /// Switch to screen `0`=phone, `1`=code, `2`=password, `3`=dialogs.
    Screen(i32),
    /// Replace the bottom status line.
    Status(String),
    /// Replace the dialog list model.
    Dialogs(Vec<DialogData>),
    /// Select a dialog row by index (`-1` clears the selection).
    Selected(i32),
}

/// Actions emitted by the UI towards the application layer.
#[derive(Debug)]
pub enum UserAction {
    /// The user submitted a phone number.
    SubmitPhone(String),
    /// The user submitted a login code.
    SubmitCode(String),
    /// The user submitted a 2FA password.
    SubmitPassword(String),
    /// The user pressed "Back" on the code/password screen.
    BackToPhone,
    /// The user picked a dialog row.
    PickDialog(usize),
}

/// Register window callbacks. Each handler does one non-blocking channel send.
pub fn attach_callbacks(window: &AppWindow, actions: std::sync::mpsc::Sender<UserAction>) {
    let tx = actions.clone();
    window.on_submit_phone(move |value| {
        let _ = tx.send(UserAction::SubmitPhone(value.into()));
    });

    let tx = actions.clone();
    window.on_submit_code(move |value| {
        let _ = tx.send(UserAction::SubmitCode(value.into()));
    });

    let tx = actions.clone();
    window.on_submit_password(move |value| {
        let _ = tx.send(UserAction::SubmitPassword(value.into()));
    });

    let tx = actions.clone();
    window.on_back(move || {
        let _ = tx.send(UserAction::BackToPhone);
    });

    window.on_pick_dialog(move |index| {
        let _ = actions.send(UserAction::PickDialog(index as usize));
    });
}

/// Apply one queued event to the window; called by the Slint polling timer.
pub fn apply_event(window: &slint::Weak<AppWindow>, event: AppEvent) {
    let Some(window) = window.upgrade() else {
        return;
    };
    match event {
        AppEvent::Screen(index) => window.set_screen(index),
        AppEvent::Status(text) => window.set_status(text.into()),
        AppEvent::Selected(index) => window.set_selected(index),
        AppEvent::Dialogs(items) => window.set_dialogs(to_model(items)),
    }
}

/// Convert plain dialog data into the generated Slint model type.
fn to_model(items: Vec<DialogData>) -> ModelRc<DialogItem> {
    let rows = items
        .into_iter()
        .map(|dialog| DialogItem {
            title: dialog.title.into(),
            unread: dialog.unread,
            messages: ModelRc::new(VecModel::from(
                dialog
                    .messages
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            )),
        })
        .collect::<Vec<_>>();
    ModelRc::new(VecModel::from(rows))
}

#[cfg(test)]
mod tests {
    use super::{to_model, AppEvent, DialogData, UserAction};
    use slint::Model as _;

    #[test]
    fn event_types_are_compiled() {
        let _event = AppEvent::Status("ready".into());
        let _action = UserAction::PickDialog(0);
    }

    #[test]
    fn dialog_model_keeps_all_fields() {
        let model = to_model(vec![DialogData {
            title: "Alice".into(),
            unread: 2,
            messages: vec!["hi".into(), "there".into()],
        }]);

        let row = model.row_data(0).expect("first row");
        assert_eq!(row.title.as_str(), "Alice");
        assert_eq!(row.unread, 2);
        assert_eq!(row.messages.row_count(), 2);
    }
}
