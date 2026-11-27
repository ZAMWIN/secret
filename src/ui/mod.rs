//! UI layer. Slint renders a snapshot and emits actions; no async and no
//! network calls happen here. Callbacks only push into a Tokio mpsc channel.

use std::path::{Path, PathBuf};

use slint::{Model as _, ModelRc, VecModel};

use crate::app::settings::Preferences;
use crate::tg::client::{chat_key, ProfileInfo};
use crate::tg::{DialogInfo, FolderInfo, MediaKind, MessageInfo, SearchHit};
use crate::utils::date_format;

mod history;
#[cfg(test)]
mod media_tests;
#[cfg(windows)]
mod taskbar;

slint::include_modules!();

/// Events emitted by the application layer towards the UI.
#[derive(Debug)]
pub enum AppEvent {
    /// Switch to screen `0`=phone, `1`=code, `2`=password, `3`=dialogs.
    Screen(i32),
    /// Replace the bottom status line.
    Status(String),
    /// Replace the dialog list model with real conversations.
    Dialogs(Vec<DialogInfo>),
    /// Append the next page of dialogs without rebuilding existing bubbles.
    DialogsAppend(Vec<DialogInfo>),
    /// Display the loading state while populating the first page.
    DialogsPageStarted,
    /// Release the sidebar's page request and indicate whether the cursor has more.
    DialogsPageFinished(bool),
    /// Replace the sidebar buttons with the user's chat filters.
    Folders(Vec<FolderInfo>),
    /// Account unread counts for the inbox, archive and each custom folder.
    UnreadTotals {
        inbox: i32,
        archive: i32,
        folders: Vec<(i32, i32)>,
    },
    /// Attach loaded message history to the dialog row at `index`.
    History {
        /// Row index in the dialog list.
        index: usize,
        /// Messages in chronological order.
        messages: Vec<MessageInfo>,
        /// Unread count used to draw the "Unread messages" marker.
        unread: i32,
        /// Whether older pages can still be requested.
        more: bool,
        /// Persisted text draft for this conversation.
        draft: String,
    },
    /// Select a dialog row by index (`-1` clears the selection).
    Selected(i32),
    /// Clear the message composer after a send action was accepted.
    ClearDraft,
    /// Stable chat key for the active typing indicator, or empty on expiry.
    Typing(String),
    /// Acknowledge exactly the composer contents that were accepted.
    DraftSubmitted {
        chat: String,
        text: String,
        reply_to: Option<i32>,
        edit_id: Option<i32>,
    },
    /// Prepend an older page of history without moving the viewport.
    OlderMessages {
        /// Stable identity of the active chat.
        chat: String,
        /// Older messages in chronological order.
        messages: Vec<MessageInfo>,
        /// Whether the new cursor can advance again.
        more: bool,
    },
    /// Release the scroll guard after an ignored or failed page request.
    OlderPageFinished,
    /// Append one live message to the chat pane at `index`.
    AppendMessage {
        /// Row index in the dialog list.
        index: usize,
        /// Incoming or outgoing message from the update stream.
        message: MessageInfo,
    },
    /// Replace one bubble, e.g. an optimistic copy by its server version.
    ReplaceMessage {
        /// Row index in the dialog list.
        index: usize,
        /// Bubble index inside that row's message model.
        row: usize,
        /// Accepted message snapshot.
        message: MessageInfo,
    },
    /// A background download finished for the message with this id.
    MediaReady {
        /// Current sidebar row of the chat that requested the media.
        index: usize,
        /// Server id of the message whose attachment is ready.
        msg_id: i32,
        /// Path of the cached image.
        path: PathBuf,
    },
    /// The high-resolution copy finished downloading.
    FullMediaReady {
        /// Server id of the message whose full image is ready.
        msg_id: i32,
        /// Path of the cached full image.
        path: PathBuf,
    },
    /// Show the given cached image in the full-window lightbox.
    Lightbox {
        /// Server id of the image being shown.
        msg_id: i32,
        /// Path of the cached image to display.
        path: PathBuf,
    },
    /// Hide the lightbox overlay.
    LightboxClose,
    /// Show the reply banner above the composer.
    ReplyTo {
        /// Server id of the message being answered.
        msg_id: i32,
        /// Short preview shown in the banner.
        preview: String,
    },
    /// Put the composer into edit mode for one message.
    EditDraft {
        /// Server id of the message being edited.
        msg_id: i32,
        /// Existing text copied into the composer.
        text: String,
    },
    /// Remove any reply/edit banner from the composer.
    ComposerModeClear,
    /// Remove one bubble from the open chat.
    DeleteMessage {
        /// Row index of the dialog in the sidebar.
        index: usize,
        /// Bubble row to remove.
        row: usize,
    },
    /// Clear the unread marker after the chat was read.
    UnreadCleared {
        /// Row index of the dialog in the sidebar.
        index: usize,
    },
    /// Show the logged-in account on the settings screen.
    Profile(ProfileInfo),
    /// Drop the profile snapshot when the account signs out.
    ProfileCleared,
    PeerProfile(crate::tg::profile::PeerProfile),
    PeerPresence(String),
    /// Apply locally stored appearance and keyboard settings.
    Preferences(Preferences),
    /// Display the current size of the media cache.
    CacheSize(String),
    AttachmentProgress {
        label: String,
        cancel: bool,
    },
    /// Replace the sidebar with global search results.
    SearchResults(Vec<SearchHit>, bool),
    SearchPending(bool),
    /// Return the sidebar to the normal dialog list.
    SearchCleared,
    /// Replace the chat feed with in-chat search results.
    ChatSearch(Vec<MessageInfo>, bool),
    ChatSearchPending(bool),
    /// Return the chat feed to the normal history.
    ChatSearchClear,
    Historical(Option<i32>),
    /// The destination picker for a specific message and its source chat.
    ForwardTargets {
        chat: String,
        id: i32,
        targets: Vec<(String, String)>,
    },
    /// Move the Vim navigation cursor.
    VimCursor(i32),
    /// Focus the message composer after `i`.
    FocusComposer,
    /// Drop keyboard focus after `Esc`.
    UnfocusComposer,
    /// Move one existing sidebar row, updating only its fields.
    DialogMoved {
        /// Previous index of the row.
        from: usize,
        /// New index of the row.
        to: usize,
        /// New preview text.
        preview: String,
        /// New unread count.
        unread: i32,
    },
}

#[derive(Debug)]
pub enum MessageCommand {
    Copy,
    Reply,
    Edit,
    Delete,
    Forward,
}

#[derive(Debug, Clone, Copy)]
pub enum DialogCommand {
    Read,
    Archive(bool),
    Pin(bool),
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
    /// The user submitted the composer (send, reply, or edit).
    SendText {
        /// Chat displayed when this draft was submitted.
        chat: String,
        /// Draft text, possibly multi-line.
        text: String,
        /// Message id being answered, if a reply banner is active.
        reply_to: Option<i32>,
        /// Message id being edited, if edit mode is active.
        edit_id: Option<i32>,
    },
    /// Persist a user edit under the chat displayed when it was typed.
    DraftEdited {
        chat: String,
        text: String,
    },
    /// Flush local changes and stop the worker when the window closes.
    Shutdown,
    /// The user picked a sidebar folder by filter id (`-1` = archive).
    PickFolder(i32),
    /// The user clicked a photo bubble to open the lightbox.
    OpenLightbox(i32),
    /// The user closed the lightbox.
    CloseLightbox,
    /// The user clicked the attachment button.
    PickAttachment {
        chat: String,
        caption: String,
    },
    CancelAttachment,
    /// A message menu command scoped to the chat shown when it was chosen.
    MessageMenu {
        chat: String,
        id: i32,
        command: MessageCommand,
    },
    /// Forward the given message after a destination is chosen.
    ForwardMessage {
        chat: String,
        id: i32,
        destination: String,
    },
    /// Mutate a dialog selected by stable key, independent of its row number.
    DialogMenu {
        chat: String,
        command: DialogCommand,
    },
    /// Load the latest editable outgoing message into an empty composer.
    EditLatest(String),
    /// Resend a failed pending message using its existing nonce.
    RetrySend {
        chat: String,
        id: i32,
    },
    /// Remove a failed pending message locally.
    DismissSend {
        chat: String,
        id: i32,
    },
    /// The user cancelled an active reply or edit banner.
    CancelComposerMode,
    /// The feed was scrolled to its bottom and the chat can be marked read.
    MarkRead(String),
    /// The gear button was clicked.
    OpenSettings,
    /// Leave the settings screen.
    CloseSettings,
    /// Sign out and return to the phone screen.
    LogOut,
    /// Delete all cached media files.
    ClearCache,
    /// Copy the Telegram account's numeric ID.
    CopyProfileId(String),
    OpenPeerProfile(String),
    ClosePeerProfile,
    /// Persist appearance and keyboard settings locally.
    SavePreferences(Preferences),
    /// The sidebar search box changed.
    SearchGlobal(String),
    /// A global search result was clicked.
    PickSearchResult(usize),
    /// The chat header search box changed.
    LocalSearch(String),
    /// The chat header search box was cleared.
    ClearLocalSearch,
    MoreGlobalSearch,
    MoreChatSearch,
    JumpSearch {
        chat: String,
        id: Option<i32>,
    },
    /// A Vim navigation key was pressed outside text inputs.
    VimKey(String),
    /// The sidebar list was scrolled to its bottom.
    LoadMoreDialogs,
    /// The chat feed was scrolled to its top.
    LoadOlder(String),
}

/// Empty or whitespace-only drafts never become send actions.
fn should_send(text: &str) -> bool {
    !text.trim().is_empty()
}

/// Slint passes `0` for an inactive reply/edit id.
fn id_or_none(id: i32) -> Option<i32> {
    (id > 0).then_some(id)
}

/// Register window callbacks. Each handler does one non-blocking channel send.
pub fn attach_callbacks(
    window: &AppWindow,
    actions: tokio::sync::mpsc::UnboundedSender<UserAction>,
) {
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

    let tx = actions.clone();
    window.on_pick_dialog(move |index| {
        let _ = tx.send(UserAction::PickDialog(index as usize));
    });

    let tx = actions.clone();
    window.on_send_message(move |chat, value, reply_to, edit_id| {
        if !chat.is_empty() && should_send(&value) {
            let _ = tx.send(UserAction::SendText {
                chat: chat.into(),
                text: value.into(),
                reply_to: id_or_none(reply_to),
                edit_id: id_or_none(edit_id),
            });
        }
    });

    let tx = actions.clone();
    window.on_draft_edited(move |chat, text| {
        if !chat.is_empty() {
            let _ = tx.send(UserAction::DraftEdited {
                chat: chat.into(),
                text: text.into(),
            });
        }
    });

    let tx = actions.clone();
    window.on_edit_latest(move |chat| {
        if !chat.is_empty() {
            let _ = tx.send(UserAction::EditLatest(chat.into()));
        }
    });

    let tx = actions.clone();
    window.on_pick_folder(move |value| {
        let _ = tx.send(UserAction::PickFolder(value));
    });

    let tx = actions.clone();
    window.on_open_lightbox(move |msg_id| {
        let _ = tx.send(UserAction::OpenLightbox(msg_id));
    });

    let tx = actions.clone();
    window.on_close_lightbox(move || {
        let _ = tx.send(UserAction::CloseLightbox);
    });

    let tx = actions.clone();
    window.on_pick_attachment(move |chat, caption| {
        let _ = tx.send(UserAction::PickAttachment {
            chat: chat.into(),
            caption: caption.into(),
        });
    });
    let tx = actions.clone();
    window.on_cancel_attachment(move || {
        let _ = tx.send(UserAction::CancelAttachment);
    });

    let tx = actions.clone();
    window.on_message_action(move |action, chat, id| {
        let command = match action.as_str() {
            "copy" => MessageCommand::Copy,
            "reply" => MessageCommand::Reply,
            "delete" => MessageCommand::Delete,
            "edit" => MessageCommand::Edit,
            "forward" => MessageCommand::Forward,
            _ => return,
        };
        let _ = tx.send(UserAction::MessageMenu {
            chat: chat.into(),
            id,
            command,
        });
    });

    let tx = actions.clone();
    window.on_forward_message(move |chat, id, destination| {
        let _ = tx.send(UserAction::ForwardMessage {
            chat: chat.into(),
            id,
            destination: destination.into(),
        });
    });

    let tx = actions.clone();
    window.on_dialog_action(move |chat, action, value| {
        let command = match action.as_str() {
            "read" => DialogCommand::Read,
            "archive" => DialogCommand::Archive(value),
            "pin" => DialogCommand::Pin(value),
            _ => return,
        };
        let _ = tx.send(UserAction::DialogMenu {
            chat: chat.into(),
            command,
        });
    });

    let tx = actions.clone();
    window.on_failed_send_action(move |chat, id, retry| {
        let chat = chat.into();
        let action = if retry {
            UserAction::RetrySend { chat, id }
        } else {
            UserAction::DismissSend { chat, id }
        };
        let _ = tx.send(action);
    });

    let tx = actions.clone();
    window.on_cancel_composer_mode(move || {
        let _ = tx.send(UserAction::CancelComposerMode);
    });

    let tx = actions.clone();
    window.on_feed_bottom_reached(move |chat| {
        let _ = tx.send(UserAction::MarkRead(chat.into()));
    });

    let tx = actions.clone();
    window.on_open_settings(move || {
        let _ = tx.send(UserAction::OpenSettings);
    });
    let tx = actions.clone();
    window.on_open_peer_profile(move |chat| {
        let _ = tx.send(UserAction::OpenPeerProfile(chat.into()));
    });
    let tx = actions.clone();
    window.on_close_peer_profile(move || {
        let _ = tx.send(UserAction::ClosePeerProfile);
    });

    let tx = actions.clone();
    window.on_close_settings(move || {
        let _ = tx.send(UserAction::CloseSettings);
    });

    let tx = actions.clone();
    window.on_log_out(move || {
        let _ = tx.send(UserAction::LogOut);
    });

    let tx = actions.clone();
    window.on_clear_cache(move || {
        let _ = tx.send(UserAction::ClearCache);
    });

    let tx = actions.clone();
    window.on_copy_profile_id(move |id| {
        let _ = tx.send(UserAction::CopyProfileId(id.into()));
    });

    let tx = actions.clone();
    window.on_save_preferences(move |dark, size, vim| {
        let _ = tx.send(UserAction::SavePreferences(Preferences::new(
            dark, size, vim,
        )));
    });

    let tx = actions.clone();
    window.on_global_search(move |query| {
        let _ = tx.send(UserAction::SearchGlobal(query.into()));
    });

    let tx = actions.clone();
    window.on_pick_search_result(move |index| {
        let _ = tx.send(UserAction::PickSearchResult(index as usize));
    });

    let tx = actions.clone();
    window.on_local_search(move |query| {
        let _ = tx.send(UserAction::LocalSearch(query.into()));
    });

    let tx = actions.clone();
    window.on_clear_local_search(move || {
        let _ = tx.send(UserAction::ClearLocalSearch);
    });
    let tx = actions.clone();
    window.on_more_global_search(move || {
        let _ = tx.send(UserAction::MoreGlobalSearch);
    });
    let tx = actions.clone();
    window.on_more_chat_search(move || {
        let _ = tx.send(UserAction::MoreChatSearch);
    });
    let tx = actions.clone();
    window.on_jump_search(move |chat, id| {
        let _ = tx.send(UserAction::JumpSearch {
            chat: chat.into(),
            id: (id > 0).then_some(id),
        });
    });

    let tx = actions.clone();
    window.on_vim_key(move |key| {
        let _ = tx.send(UserAction::VimKey(key.into()));
    });

    let tx = actions.clone();
    window.on_dialogs_bottom_reached(move || {
        let _ = tx.send(UserAction::LoadMoreDialogs);
    });

    let tx = actions.clone();
    window.on_feed_top_reached(move |chat| {
        let _ = tx.send(UserAction::LoadOlder(chat.into()));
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
        AppEvent::Selected(index) => {
            window.set_selected(index);
            if index < 0 {
                window.set_feed_chat("".into());
                window.set_feed_messages(ModelRc::default());
                window.set_has_older(false);
                window.set_older_loading(false);
                window.set_feed_anchor_id(0);
                window.set_feed_laid_out_tail_id(0);
                window.set_feed_follow_end(false);
                window.set_feed_scroll(0.0);
            }
        }
        AppEvent::Typing(chat) => window.set_typing_chat(chat.into()),
        AppEvent::ClearDraft => {
            window.set_draft("".into());
            window.set_suspended_draft("".into());
        }
        AppEvent::DraftSubmitted {
            chat,
            text,
            reply_to,
            edit_id,
        } => {
            if window.get_feed_chat() == chat.as_str()
                && window.get_draft() == text.as_str()
                && id_or_none(window.get_editing_id()) == edit_id
                && id_or_none(window.get_reply_to_id()) == reply_to
            {
                window.set_draft(window.get_suspended_draft());
                window.set_suspended_draft("".into());
                window.set_editing_id(0);
                window.set_reply_to_id(0);
            }
        }
        AppEvent::Dialogs(items) => {
            let model = map_dialogs(&items);
            if let Some((index, mut row)) = model
                .iter()
                .enumerate()
                .find(|(_, row)| row.peer_key == window.get_feed_chat())
            {
                row.messages = window.get_feed_messages();
                model.set_row_data(index, row);
            }
            window.set_dialogs(model);
        }
        AppEvent::DialogsAppend(items) => {
            let model = window.get_dialogs();
            for item in &items {
                let _ = model.push_row(map_dialog(item));
            }
        }
        AppEvent::DialogsPageStarted => window.set_dialogs_loading(true),
        AppEvent::DialogsPageFinished(more) => {
            window.set_has_more_dialogs(more);
            window.set_dialogs_loading(false);
        }

        AppEvent::Folders(items) => window.set_folders(map_folders(&items)),
        AppEvent::UnreadTotals {
            inbox,
            archive,
            folders,
        } => {
            let changed = window.get_inbox_unread() != inbox;
            window.set_inbox_unread(inbox);
            window.set_archive_unread(archive);
            let model = window.get_folders();
            for (index, mut row) in model.iter().enumerate() {
                let count = folders
                    .iter()
                    .find(|(id, _)| *id == row.id)
                    .map_or(0, |(_, count)| *count);
                if row.unread != count {
                    row.unread = count;
                    model.set_row_data(index, row);
                }
            }
            #[cfg(windows)]
            if changed {
                taskbar::update(window.window(), inbox);
            }
            #[cfg(not(windows))]
            let _ = changed;
        }
        AppEvent::MediaReady {
            index,
            msg_id,
            path,
        } => {
            let dialogs = window.get_dialogs();
            if let Some(dialog) = dialogs.row_data(index) {
                let messages = dialog.messages;
                if let Some(row) = (0..messages.row_count()).find(|&row| {
                    messages
                        .row_data(row)
                        .is_some_and(|bubble| bubble.id == msg_id)
                }) {
                    set_bubble_image(&messages, row, &path);
                }
            }
        }
        AppEvent::FullMediaReady { msg_id, path } => {
            if window.get_lightbox_msg_id() == msg_id {
                let Some(image) = load_bubble_image(&path) else {
                    return;
                };
                window.set_lightbox_image(image);
            }
        }
        AppEvent::Lightbox { msg_id, path } => {
            let Some(image) = load_bubble_image(&path) else {
                return;
            };
            window.set_lightbox_image(image);
            window.set_lightbox_msg_id(msg_id);
            window.set_lightbox_open(true);
        }
        AppEvent::LightboxClose => window.set_lightbox_open(false),
        AppEvent::ReplyTo { msg_id, preview } => {
            if window.get_editing_id() > 0 {
                window.set_draft(window.get_suspended_draft());
                window.set_suspended_draft("".into());
            }
            window.set_reply_to_id(msg_id);
            window.set_reply_to_text(preview.into());
            window.set_editing_id(0);
            window.set_focus_request(window.get_focus_request() + 1);
        }
        AppEvent::EditDraft { msg_id, text } => {
            if window.get_editing_id() == 0 {
                window.set_suspended_draft(window.get_draft());
            }
            window.set_editing_id(msg_id);
            window.set_draft(text.into());
            window.set_reply_to_id(0);
            window.set_focus_request(window.get_focus_request() + 1);
        }
        AppEvent::ComposerModeClear => {
            if window.get_editing_id() > 0 {
                window.set_draft(window.get_suspended_draft());
                window.set_suspended_draft("".into());
            }
            window.set_reply_to_id(0);
            window.set_editing_id(0);
        }
        AppEvent::DeleteMessage { index, row } => {
            if let Some(dialog) = window.get_dialogs().row_data(index) {
                if dialog.peer_key == window.get_feed_chat()
                    && dialog.messages.row_data(row).map(|bubble| bubble.id)
                        == Some(window.get_feed_anchor_id())
                {
                    window.set_feed_anchor_id(0);
                }
                history::remove(&dialog.messages, row);
                window.set_feed_scroll(
                    window
                        .get_feed_scroll()
                        .max(window.get_feed_bottom_offset()),
                );
            }
        }
        AppEvent::UnreadCleared { index } => {
            let model = window.get_dialogs();
            if let Some(mut dialog) = model.row_data(index) {
                for row in 0..dialog.messages.row_count() {
                    if let Some(mut bubble) = dialog.messages.row_data(row) {
                        if bubble.unread_before {
                            bubble.unread_before = false;
                            dialog.messages.set_row_data(row, bubble);
                        }
                    }
                }
                dialog.unread = 0;
                model.set_row_data(index, dialog);
            }
        }
        AppEvent::DialogMoved {
            from,
            to,
            preview,
            unread,
        } => {
            let model = window.get_dialogs();
            if let Some(mut row) = model.row_data(from) {
                row.preview = preview.into();
                row.unread = unread;
                if from != to {
                    // Move just this row: the whole model (and the cached
                    // bubbles of the open chat) stays intact.
                    let _ = model.remove_row(from);
                    let _ = model.insert_row(to, row);
                } else {
                    model.set_row_data(from, row);
                }
            }
        }
        AppEvent::OlderMessages {
            chat,
            messages,
            more,
        } => {
            if window.get_feed_chat() == chat.as_str() {
                history::prepend(&window, &messages);
                window.set_has_older(more);
                window.set_older_loading(false);
            }
        }
        AppEvent::OlderPageFinished => window.set_older_loading(false),
        AppEvent::AppendMessage { index, message } => {
            let model = window.get_dialogs();
            if let Some(mut row) = model.row_data(index) {
                history::append(&row.messages, &message);
                row.preview = message.text.as_str().into();
                if !message.is_outgoing
                    && window.get_feed_follow_end()
                    && !window.get_chat_search_active()
                {
                    window.invoke_feed_bottom_reached(row.peer_key.clone());
                }
                model.set_row_data(index, row);
            }
        }
        AppEvent::ReplaceMessage {
            index,
            row,
            message,
        } => {
            let model = window.get_dialogs();
            if let Some(mut dialog) = model.row_data(index) {
                if let Some(previous) = dialog.messages.row_data(row) {
                    if dialog.peer_key == window.get_feed_chat() {
                        if previous.id == window.get_feed_anchor_id() {
                            window.set_feed_anchor_id(message.id);
                        }
                        if previous.id == window.get_feed_laid_out_tail_id() {
                            window.set_feed_laid_out_tail_id(message.id);
                        }
                    }
                    history::replace(&dialog.messages, row, &message);
                    dialog.preview = message.text.as_str().into();
                    model.set_row_data(index, dialog);
                }
            }
        }
        AppEvent::Profile(profile) => {
            window.set_profile_letter(avatar(&profile.name).into());
            window.set_profile_name(profile.name.into());
            window.set_profile_username(profile.username.into());
            window.set_profile_id(profile.id.into());
            window.set_profile_phone(profile.phone.into());
            window.set_profile_photo(avatar_image(profile.photo.as_deref()));
        }
        AppEvent::ProfileCleared => {
            window.set_profile_letter("".into());
            window.set_profile_name("".into());
            window.set_profile_username("".into());
            window.set_profile_id("".into());
            window.set_profile_phone("".into());
            window.set_profile_photo(slint::Image::default());
        }
        AppEvent::PeerProfile(profile) => {
            if window.get_feed_chat().as_str() == profile.id && window.get_peer_profile_open() {
                window.set_peer_profile_name(profile.name.clone().into());
                window.set_peer_profile_letter(avatar(&profile.name).into());
                window.set_peer_profile_username(profile.username.into());
                window.set_peer_profile_id(profile.id.into());
                window.set_peer_profile_photo(avatar_image(profile.photo.as_deref()));
            }
        }
        AppEvent::PeerPresence(status) => window.set_peer_presence(status.into()),
        AppEvent::Preferences(preferences) => {
            window.set_dark_mode(preferences.dark);
            window.set_font_percent(preferences.font_percent);
            window.set_vim_enabled(preferences.vim);
        }
        AppEvent::CacheSize(size) => window.set_cache_size(size.into()),
        AppEvent::AttachmentProgress { label, cancel } => {
            window.set_attachment_status(label.into());
            window.set_cancel_upload(cancel);
        }
        AppEvent::SearchResults(hits, more) => {
            window.set_search_active(true);
            window.set_search_results(map_search_hits(&hits));
            window.set_more_global_hits(more);
            window.set_global_search_pending(false);
        }
        AppEvent::SearchPending(pending) => {
            window.set_search_results(map_search_hits(&[]));
            window.set_search_active(pending);
            window.set_global_search_pending(pending);
            window.set_more_global_hits(false);
        }
        AppEvent::SearchCleared => {
            window.set_search_active(false);
            window.set_more_global_hits(false);
            window.set_search_results(map_search_hits(&[]));
            window.set_global_query("".into());
        }
        AppEvent::ChatSearch(messages, more) => {
            window.set_chat_results(map_messages(&messages));
            window.set_chat_search_active(true);
            window.set_more_chat_hits(more);
            window.set_chat_search_pending(false);
        }
        AppEvent::ChatSearchPending(pending) => {
            window.set_chat_results(map_messages(&[]));
            window.set_chat_search_active(pending);
            window.set_chat_search_pending(pending);
            window.set_more_chat_hits(false);
        }
        AppEvent::Historical(target) => {
            window.set_historical(target.is_some());
            if let Some(id) = target {
                window.invoke_jump_to_message(id);
            }
        }
        AppEvent::ChatSearchClear => {
            window.set_chat_search_active(false);
            window.set_more_chat_hits(false);
            window.set_chat_results(map_messages(&[]));
            window.set_chat_query("".into());
        }
        AppEvent::ForwardTargets { chat, id, targets } => {
            if window.get_feed_chat() == chat.as_str() && window.get_screen() == 3 {
                let rows: Vec<_> = targets
                    .into_iter()
                    .map(|(key, title)| ForwardTarget {
                        key: key.into(),
                        title: title.into(),
                    })
                    .collect();
                window.set_forward_targets(ModelRc::new(VecModel::from(rows)));
                window.invoke_show_forward_picker(chat.into(), id);
            }
        }
        AppEvent::VimCursor(index) => window.set_vim_cursor(index),
        AppEvent::FocusComposer => {
            window.set_focus_request(window.get_focus_request() + 1);
        }
        AppEvent::UnfocusComposer => {
            window.set_unfocus_request(window.get_unfocus_request() + 1);
        }
        AppEvent::History {
            index,
            messages,
            unread,
            more,
            draft,
        } => {
            let model = window.get_dialogs();
            if let Some(mut row) = model.row_data(index) {
                let messages = map_messages_with_unread(&messages, unread);
                row.messages = messages.clone();
                window.set_jump_message_id(0);
                window.set_feed_chat(row.peer_key.clone());
                window.set_draft(draft.into());
                window.set_suspended_draft("".into());
                window.set_editing_id(0);
                window.set_reply_to_id(0);
                window.set_feed_anchor_id(0);
                window.set_feed_laid_out_tail_id(0);
                window.set_feed_follow_end(true);
                window.set_feed_messages(messages);
                window.set_has_older(more);
                window.set_older_loading(false);
                model.set_row_data(index, row);
                window.set_feed_scroll(window.get_feed_bottom_offset());
            }
        }
    }
}

/// Map one protocol dialog into a sidebar row.
pub fn map_dialog(dialog: &DialogInfo) -> DialogItem {
    DialogItem {
        peer_key: chat_key(dialog.peer.id).into(),
        title: dialog.title.as_str().into(),
        unread: dialog.unread_count.max(i32::from(dialog.unread_mark)),
        preview: dialog.preview.as_str().into(),
        date: dialog.date.as_str().into(),
        avatar: avatar(&dialog.title).into(),
        photo: avatar_image(dialog.photo.as_deref()),
        is_pinned: dialog.is_pinned,
        is_archived: dialog.is_archived,
        messages: ModelRc::new(VecModel::from(Vec::<ChatMessage>::new())),
    }
}

/// Map protocol dialogs into the Slint model used by the sidebar.
pub fn map_dialogs(items: &[DialogInfo]) -> ModelRc<DialogItem> {
    let rows = items.iter().map(map_dialog).collect::<Vec<_>>();
    ModelRc::new(VecModel::from(rows))
}

/// Map real chat filters into the dynamic Slint sidebar model.
pub fn map_folders(items: &[FolderInfo]) -> ModelRc<FolderItem> {
    let rows = items
        .iter()
        .map(|folder| FolderItem {
            id: folder.id,
            title: folder.title.as_str().into(),
            unread: 0,
        })
        .collect::<Vec<_>>();
    ModelRc::new(VecModel::from(rows))
}

/// Map global search hits into the sidebar's result model.
pub fn map_search_hits(hits: &[SearchHit]) -> ModelRc<SearchResultItem> {
    let rows = hits
        .iter()
        .enumerate()
        .map(|(index, hit)| SearchResultItem {
            title: hit.title.as_str().into(),
            preview: hit.preview.as_str().into(),
            index: index as i32,
        })
        .collect::<Vec<_>>();
    ModelRc::new(VecModel::from(rows))
}

/// Map protocol messages into the Slint model used by the chat pane.
pub fn map_messages(items: &[MessageInfo]) -> ModelRc<ChatMessage> {
    map_messages_with_unread(items, 0)
}

/// Map messages with an unread marker before the first unread bubble.
pub fn map_messages_with_unread(items: &[MessageInfo], unread: i32) -> ModelRc<ChatMessage> {
    let unread_from = (unread > 0).then(|| {
        items
            .len()
            .saturating_sub(usize::try_from(unread).unwrap_or(usize::MAX))
    });
    let mut rows = Vec::with_capacity(items.len());
    for (index, message) in items.iter().enumerate() {
        let mut bubble = map_one_message(message);
        bubble.unread_before = unread_from == Some(index);
        history::decorate(rows.last(), &mut bubble);
        rows.push(bubble);
    }
    ModelRc::new(VecModel::from(rows))
}

/// Map one protocol message into a Slint chat bubble.
pub fn map_one_message(message: &MessageInfo) -> ChatMessage {
    let loaded = bubble_image(message.media_path.as_deref());
    ChatMessage {
        id: message.id,
        text: message.text.as_str().into(),
        image: loaded.image,
        image_failed: loaded.failed,
        has_media: message.media.is_some(),
        is_sticker: message
            .media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::Sticker),
        rich_text: styled_text(message),
        is_outgoing: message.is_outgoing,
        time: date_format::format_time(message.date).into(),
        is_read: message.is_read,
        day: "".into(),
        day_key: date_format::format_day_separator(message.date).into(),
        unread_before: false,
        sender_key: if message.is_outgoing {
            "self".into()
        } else {
            message.sender.map_or_else(Default::default, |peer| {
                crate::tg::client::chat_key(peer).into()
            })
        },
        timestamp: message.date,
        grouped: false,
        failed: message.failed,
        reply_to: message.reply_to.unwrap_or(0),
    }
}

/// Parse the protocol layer's Markdown into Slint's styled text.
///
/// A malformed markup string falls back to unformatted text so that a single
/// odd entity can never blank out a message bubble.
fn styled_text(message: &MessageInfo) -> slint::StyledText {
    slint::StyledText::from_markdown(&message.rich_text)
        .unwrap_or_else(|_| slint::StyledText::from_plain_text(&message.text))
}

/// A decoded bubble image and whether decoding failed.
struct BubbleImage {
    image: slint::Image,
    failed: bool,
}

/// Load a cached file into a Slint image, reporting formats we cannot decode.
fn load_bubble_image(path: &Path) -> Option<slint::Image> {
    let image = if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("webp"))
    {
        std::fs::read(path)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| decode_sticker(&bytes))
    } else {
        slint::Image::load_from_path(path).map_err(anyhow::Error::from)
    };
    match image {
        Ok(image) if image.size().width > 0 => Some(image),
        Ok(_) => {
            tracing::warn!(path = ?path, "chat image has no pixels");
            None
        }
        Err(err) => {
            tracing::warn!(error = %err, path = ?path, "cannot decode chat image");
            None
        }
    }
}

fn decode_sticker(bytes: &[u8]) -> anyhow::Result<slint::Image> {
    // A still WebP can carry transparency. An animated VP8X container is not
    // a static Telegram sticker, even if a decoder can display its first frame.
    anyhow::ensure!(
        bytes.len() >= 20 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        "invalid WebP sticker header"
    );
    anyhow::ensure!(
        &bytes[12..16] != b"VP8X" || bytes.get(20).is_some_and(|flags| flags & 2 == 0),
        "animated WebP sticker is unsupported"
    );
    Ok(slint::Image::load_from_data(bytes, Some("webp"))?)
}

/// Image for a bubble; `failed` distinguishes a bad file from a pending one.
fn bubble_image(path: Option<&Path>) -> BubbleImage {
    let Some(path) = path.filter(|path| path.is_file()) else {
        return BubbleImage {
            image: slint::Image::default(),
            failed: false,
        };
    };
    match load_bubble_image(path) {
        Some(image) => BubbleImage {
            image,
            failed: false,
        },
        None => BubbleImage {
            image: slint::Image::default(),
            failed: true,
        },
    }
}

/// Apply a finished download to one bubble without passing a path to Slint.
fn set_bubble_image(messages: &ModelRc<ChatMessage>, row: usize, path: &Path) -> bool {
    let Some(mut bubble) = messages.row_data(row) else {
        return false;
    };
    let loaded = load_bubble_image(path);
    bubble.image_failed = loaded.is_none();
    bubble.image = loaded.unwrap_or_default();
    messages.set_row_data(row, bubble);
    true
}

/// Decode cached profile-photo bytes into a Slint image.
///
/// Telegram serves JPEG photos; undecodable or absent bytes fall back to the
/// default (empty) image, and the widget shows the letter avatar instead.
fn avatar_image(bytes: Option<&[u8]>) -> slint::Image {
    let Some(bytes) = bytes else {
        return slint::Image::default();
    };
    // Reject non-JPEG bytes before the decoder logs an error.
    if bytes.len() < 2 || bytes[..2] != [0xff, 0xd8] {
        return slint::Image::default();
    }
    slint::Image::load_from_data(bytes, Some("jpg")).unwrap_or_default()
}

/// First title character, uppercased, as the fallback avatar letter.
fn avatar(title: &str) -> String {
    title
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string()
}

#[cfg(test)]
mod tests {
    use grammers_client::session::types::{PeerAuth, PeerId, PeerRef};
    use slint::Model as _;

    use super::{
        avatar, avatar_image, id_or_none, map_dialogs, map_folders, map_messages,
        map_messages_with_unread, map_one_message, map_search_hits, should_send, styled_text,
        AppEvent, DialogInfo, FolderInfo, MessageInfo, SearchHit, UserAction,
    };
    use crate::tg::downloader::MediaRef;
    use crate::tg::MediaKind;
    use crate::utils::date_format;

    fn dialog(title: &str, unread: i32, preview: &str) -> DialogInfo {
        DialogInfo {
            title: title.into(),
            unread_count: unread,
            preview: preview.into(),
            date: String::new(),
            peer: PeerRef {
                id: PeerId::user(1).unwrap(),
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

    fn message(text: &str, outgoing: bool, date: i32, is_read: bool) -> MessageInfo {
        MessageInfo {
            text: text.into(),
            rich_text: text.into(),
            is_outgoing: outgoing,
            sender: None,
            date,
            date_label: "12:34".into(),
            id: 1,
            random_id: 0,
            reply_to: None,
            failed: false,
            sent_at_ms: 0,
            is_read,
            media: None,
            media_path: None,
        }
    }

    #[test]
    fn event_and_action_types_are_compiled() {
        let _event = AppEvent::Status("ready".into());
        let _event = AppEvent::Dialogs(Vec::new());
        let _event = AppEvent::DialogsAppend(Vec::new());
        let _action = UserAction::PickDialog(0);
        let _action = UserAction::LoadMoreDialogs;
        let _action = UserAction::SendText {
            chat: "1".into(),
            text: "hello".into(),
            reply_to: None,
            edit_id: None,
        };
        let _action = UserAction::PickFolder(-1);
        let _event = AppEvent::Folders(vec![FolderInfo {
            id: 2,
            title: "Work".into(),
            include_peers: Vec::new(),
            exclude_peers: Vec::new(),
            groups: false,
            broadcasts: false,
            exclude_archived: true,
            ..FolderInfo::default()
        }]);
        let _event = AppEvent::ClearDraft;
        let _event = AppEvent::AppendMessage {
            index: 0,
            message: message("live", false, 0, true),
        };
        let _event = AppEvent::ReplaceMessage {
            index: 0,
            row: 1,
            message: message("accepted", true, 0, true),
        };
        let _event = AppEvent::MediaReady {
            index: 0,
            msg_id: 42,
            path: std::path::PathBuf::from("cache/42.jpg"),
        };
        let _event = AppEvent::DialogMoved {
            from: 1,
            to: 0,
            preview: "live".into(),
            unread: 3,
        };
        let _event = AppEvent::FullMediaReady {
            msg_id: 42,
            path: std::path::PathBuf::from("cache/42_full.jpg"),
        };
        let _event = AppEvent::Lightbox {
            msg_id: 42,
            path: std::path::PathBuf::from("cache/42_full.jpg"),
        };
        let _event = AppEvent::LightboxClose;
        let _action = UserAction::OpenLightbox(42);
        let _action = UserAction::CloseLightbox;
        let _action = UserAction::PickAttachment {
            chat: "1".into(),
            caption: String::new(),
        };
        let _action = UserAction::MessageMenu {
            chat: "1".into(),
            id: 42,
            command: super::MessageCommand::Delete,
        };
        let _action = UserAction::CancelComposerMode;
        let _event = AppEvent::ReplyTo {
            msg_id: 42,
            preview: "hello".into(),
        };
        let _event = AppEvent::EditDraft {
            msg_id: 42,
            text: "hello".into(),
        };
        let _event = AppEvent::ComposerModeClear;
        let _event = AppEvent::DeleteMessage { index: 0, row: 0 };
        let _event = AppEvent::UnreadCleared { index: 0 };
        let _event = AppEvent::Profile(crate::tg::client::ProfileInfo {
            name: "Me".into(),
            username: "me".into(),
            id: "100".into(),
            phone: String::new(),
            photo: None,
        });
        let _event = AppEvent::SearchResults(Vec::new(), false);
        let _event = AppEvent::SearchCleared;
        let _event = AppEvent::ChatSearch(Vec::new(), false);
        let _event = AppEvent::ChatSearchClear;
        let _action = UserAction::OpenSettings;
        let _action = UserAction::CloseSettings;
        let _action = UserAction::LogOut;
        let _action = UserAction::ClearCache;
        let _action = UserAction::SearchGlobal("hi".into());
        let _action = UserAction::PickSearchResult(0);
        let _action = UserAction::LocalSearch("hi".into());
        let _action = UserAction::ClearLocalSearch;
        let _action = UserAction::MarkRead("1".into());
        let _action = UserAction::VimKey("j".into());
        let _event = AppEvent::VimCursor(1);
        let _event = AppEvent::FocusComposer;
        let _event = AppEvent::UnfocusComposer;
    }

    #[test]
    fn search_hits_keep_their_result_index() {
        let hit = SearchHit {
            title: "Alice".into(),
            preview: "hello".into(),
            peer: grammers_client::session::types::PeerRef {
                id: PeerId::user(1).expect("valid user"),
                auth: grammers_client::session::types::PeerAuth::default(),
            },
            message_id: Some(1),
            kind: Default::default(),
        };
        let model = map_search_hits(&[hit.clone(), hit]);
        let row = model.row_data(1).expect("second result");
        assert_eq!(row.title.as_str(), "Alice");
        assert_eq!(row.preview.as_str(), "hello");
        assert_eq!(row.index, 1);
    }

    #[test]
    fn inactive_slint_ids_are_none() {
        assert_eq!(id_or_none(0), None);
        assert_eq!(id_or_none(-2), None);
        assert_eq!(id_or_none(42), Some(42));
    }

    #[test]
    fn empty_drafts_do_not_create_send_actions() {
        assert!(!should_send(""));
        assert!(!should_send("   \n\t"));
        assert!(should_send("hello"));
        assert!(should_send("first line\nsecond line"));
    }

    #[test]
    fn day_separators_and_unread_marker_are_mapped_once() {
        let now = chrono::Utc::now().timestamp() as i32;
        let messages = vec![
            message("older", false, now - 86_400, true),
            message("today", false, now, true),
        ];
        let model = map_messages_with_unread(&messages, 1);
        let first = model.row_data(0).expect("first bubble");
        let last = model.row_data(1).expect("last bubble");
        assert_eq!(first.day.as_str(), "Вчера");
        assert_eq!(last.day.as_str(), "Сегодня");
        assert!(!first.unread_before);
        assert!(last.unread_before);

        let plain = map_messages(&messages);
        assert!(!plain.row_data(1).expect("last").unread_before);
    }

    #[test]
    fn dialog_mapping_keeps_title_unread_preview_and_avatar() {
        let model = map_dialogs(&[dialog("alice", 2, "hi there")]);
        let row = model.row_data(0).expect("first row");
        assert_eq!(row.title.as_str(), "alice");
        assert_eq!(row.unread, 2);
        assert_eq!(row.preview.as_str(), "hi there");
        assert_eq!(row.avatar.as_str(), "A");
        assert_eq!(row.photo, slint::Image::default());
        assert_eq!(row.messages.row_count(), 0);
    }

    #[test]
    fn folder_mapping_keeps_real_ids_and_titles() {
        let folders = vec![
            FolderInfo {
                id: 0,
                title: "All chats".into(),
                include_peers: Vec::new(),
                exclude_peers: Vec::new(),
                groups: false,
                broadcasts: false,
                exclude_archived: false,
                ..FolderInfo::default()
            },
            FolderInfo {
                id: 2,
                title: "Work".into(),
                include_peers: Vec::new(),
                exclude_peers: Vec::new(),
                groups: false,
                broadcasts: false,
                exclude_archived: true,
                ..FolderInfo::default()
            },
        ];
        let model = map_folders(&folders);
        assert_eq!(model.row_count(), 2);
        assert_eq!(model.row_data(0).unwrap().id, 0);
        assert_eq!(model.row_data(0).unwrap().title.as_str(), "All chats");
        assert_eq!(model.row_data(1).unwrap().id, 2);
        assert_eq!(model.row_data(1).unwrap().title.as_str(), "Work");
    }

    #[test]
    fn media_mapping_sets_flags_and_loads_existing_images() {
        let mut photo = message("photo", false, 0, true);
        photo.media = Some(MediaRef {
            file_id: 1,
            kind: MediaKind::Photo,
        });
        photo.media_path = Some(std::path::PathBuf::from("cache/1.jpg"));
        let bubble = map_one_message(&photo);
        assert_eq!(bubble.image, slint::Image::default());
        assert!(bubble.has_media);
        assert!(!bubble.is_sticker);

        let mut sticker = message("sticker", false, 0, true);
        sticker.media = Some(MediaRef {
            file_id: 2,
            kind: MediaKind::Sticker,
        });
        let bubble = map_one_message(&sticker);
        assert!(bubble.has_media);
        assert!(bubble.is_sticker);
    }

    #[test]
    fn media_ready_replaces_the_bubble_image_with_a_loaded_one() {
        // 1x1 RGB PNG, generated once so the test needs no runtime encoder.
        const PIXEL: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92,
            0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let dir = std::env::temp_dir().join(format!("tg-rs-image-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("pixel.png");
        std::fs::write(&path, PIXEL).expect("write png");

        let model = map_messages(&[message("photo", false, 0, true)]);
        assert!(super::set_bubble_image(&model, 0, &path));
        let bubble = model.row_data(0).expect("bubble");
        let size = bubble.image.size();
        assert_eq!((size.width, size.height), (1, 1));
        assert!(!bubble.image_failed);
        assert!(!super::set_bubble_image(&model, 5, &path));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn undecodable_sticker_falls_back_to_a_text_placeholder() {
        let dir = std::env::temp_dir().join(format!("tg-rs-webp-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("animated.webp");
        // Animated WebP starts with RIFF but Slint decodes only still frames.
        std::fs::write(&path, b"RIFF\x1a\x00\x00\x00WEBPVP8X").expect("write webp");

        let model = map_messages(&[message("sticker", false, 0, true)]);
        assert!(super::set_bubble_image(&model, 0, &path));
        let bubble = model.row_data(0).expect("bubble");
        assert_eq!(bubble.image, slint::Image::default());
        assert!(bubble.image_failed);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn invalid_photo_bytes_fall_back_to_the_letter_avatar() {
        assert_eq!(avatar_image(None), slint::Image::default());
        assert_eq!(avatar_image(Some(b"not a jpeg")), slint::Image::default());
    }

    #[test]
    fn empty_title_gets_question_mark_avatar() {
        assert_eq!(avatar(""), "?");
        let row = map_dialogs(&[dialog("", 0, "")]).row_data(0).unwrap();
        assert_eq!(row.avatar.as_str(), "?");
    }

    #[test]
    fn history_replaces_messages_on_a_dialog_row() {
        let model = map_dialogs(&[dialog("alice", 0, "")]);
        let mut row = model.row_data(0).expect("first row");
        row.messages = map_messages(&[message("hello", true, 0, false)]);
        model.set_row_data(0, row);

        let updated = model.row_data(0).expect("updated row");
        assert_eq!(updated.messages.row_count(), 1);
        let message = updated.messages.row_data(0).expect("first message");
        assert_eq!(message.text.as_str(), "hello");
        assert!(message.is_outgoing);
    }

    #[test]
    fn live_message_appends_to_a_dialog_row() {
        let model = map_dialogs(&[dialog("alice", 0, "old preview")]);
        let mut row = model.row_data(0).expect("first row");
        row.messages = map_messages(&[message("old", false, 0, true)]);
        model.set_row_data(0, row);

        let incoming = message("from phone", false, 3_661, true);
        let mut row = model.row_data(0).expect("row");
        let _ = row.messages.push_row(map_one_message(&incoming));
        row.preview = incoming.text.as_str().into();
        model.set_row_data(0, row);

        let updated = model.row_data(0).expect("updated row");
        assert_eq!(updated.messages.row_count(), 2);
        let last = updated.messages.row_data(1).expect("live bubble");
        assert_eq!(last.text.as_str(), "from phone");
        assert!(!last.is_outgoing);
        assert_eq!(last.time.as_str(), date_format::format_time(incoming.date));
        assert_eq!(updated.preview.as_str(), "from phone");
    }

    #[test]
    fn dialog_move_updates_fields_without_rebuilding_bubbles() {
        let model = map_dialogs(&[dialog("alice", 0, ""), dialog("bob", 0, "")]);
        let mut row = model.row_data(1).expect("bob row");
        row.messages = map_messages(&[message("kept history", false, 0, true)]);
        model.set_row_data(1, row);

        // Same operation as AppEvent::DialogMoved in apply_event.
        let mut row = model.row_data(1).expect("bob row");
        row.preview = "new preview".into();
        row.unread = 4;
        let _ = model.remove_row(1);
        let _ = model.insert_row(0, row);

        assert_eq!(model.row_count(), 2);
        let top = model.row_data(0).expect("top row");
        assert_eq!(top.title.as_str(), "bob");
        assert_eq!(top.preview.as_str(), "new preview");
        assert_eq!(top.unread, 4);
        assert_eq!(top.messages.row_count(), 1);
        assert_eq!(
            top.messages.row_data(0).unwrap().text.as_str(),
            "kept history"
        );
    }

    #[test]
    fn already_top_dialog_is_updated_in_place() {
        let model = map_dialogs(&[dialog("alice", 0, "")]);
        let mut row = model.row_data(0).expect("top row");
        row.messages = map_messages(&[message("kept", true, 0, false)]);
        model.set_row_data(0, row);

        // from == 0 takes the set_row_data branch, not remove/insert.
        let mut row = model.row_data(0).expect("top row");
        row.preview = "new".into();
        row.unread = 1;
        model.set_row_data(0, row);

        let updated = model.row_data(0).expect("updated row");
        assert_eq!(model.row_count(), 1);
        assert_eq!(updated.preview.as_str(), "new");
        assert_eq!(updated.unread, 1);
        assert_eq!(updated.messages.row_count(), 1);
    }

    #[test]
    fn message_mapping_keeps_text_and_direction() {
        let model = map_messages(&[
            message("hi", false, 0, true),
            message("[Sticker]", true, 3_661, true),
        ]);
        assert_eq!(model.row_count(), 2);
        let first = model.row_data(0).unwrap();
        assert_eq!(first.text.as_str(), "hi");
        assert!(!first.is_outgoing);
        assert_eq!(first.time.as_str(), date_format::format_time(0));
        let second = model.row_data(1).unwrap();
        assert_eq!(second.text.as_str(), "[Sticker]");
        assert!(second.is_outgoing);
        assert_eq!(second.time.as_str(), date_format::format_time(3_661));
        assert!(second.is_read);
    }

    #[test]
    fn slint_layout_wraps_text_and_renders_time_and_marks() {
        let markup = include_str!("../../ui/app.slint");
        assert!(
            markup.contains("msg-body := StyledText {"),
            "bubbles must render styled text"
        );
        assert!(
            markup.contains("text: msg.rich-text;"),
            "entity markup must reach the bubble"
        );
        assert!(
            markup.contains("source: msg.image;"),
            "downloaded image must reach the bubble"
        );
        assert!(
            markup.contains("Loading..."),
            "pending media needs a placeholder"
        );
        assert!(
            markup.contains("msg.is-sticker ? \"[Sticker]\" : \"[Media]\""),
            "undecodable media needs a text fallback"
        );
        assert!(
            markup.contains("msg.is-sticker ? 120px"),
            "stickers must render smaller than photos"
        );
        assert!(
            markup.contains("height: msg.is-sticker ? 120px : 200px;"),
            "media geometry must stay stable while downloading"
        );
        assert!(
            markup.contains("root.open_lightbox(msg.id)"),
            "clicking a photo must open the lightbox"
        );
        assert!(
            markup.contains("rgba(0, 0, 0, 0.86)"),
            "lightbox must dim the whole window"
        );
        assert!(
            markup.contains("root.close_lightbox();"),
            "lightbox must have a close control"
        );
        assert!(
            markup.contains("ContextMenuArea {"),
            "bubbles must expose a right-click menu"
        );
        for action in ["copy", "reply", "edit", "forward"] {
            assert!(
                markup.contains(&format!(
                    "root.message_action(\"{action}\", root.feed-chat, msg.id);"
                )),
                "context menu must provide {action}"
            );
        }
        assert!(markup.contains("delete-prompt.show()"));
        assert!(
            markup.contains("root.message_action(\"delete\", root.prompt-chat, root.prompt-id)")
        );
        assert!(
            markup.contains("root.pick_attachment(root.feed-chat, root.attachment-caption);"),
            "composer must expose the attachment button"
        );
        assert!(
            markup.contains("Reply to "),
            "reply banner must be visible above the composer"
        );
        let widgets = include_str!("../../ui/widgets.slint");
        assert!(
            widgets.contains("ev.modifiers.shift"),
            "Shift+Enter must insert a newline"
        );

        let markup = include_str!("../../ui/app.slint");
        assert!(
            markup.contains("placeholder: \"Search chats and messages\""),
            "sidebar search field must exist"
        );
        assert!(
            markup.contains("placeholder: \"Search in chat\""),
            "chat header search field must exist"
        );
        assert!(
            markup.contains("root.open_settings();"),
            "settings must be reachable from the sidebar"
        );
        let settings = include_str!("../../ui/settings.slint");
        assert!(settings.contains("Log Out"), "logout button must exist");
        assert!(
            settings.contains("Clear Cache"),
            "cache clearing button must exist"
        );
        assert!(
            settings.contains("\"@\" + root.username;"),
            "settings must show the username"
        );
        assert!(
            markup.contains("keys := FocusScope {"),
            "global key handler must exist"
        );
        assert!(
            markup.contains("root.vim_key(\"j\")"),
            "j must move the Vim cursor"
        );
        assert!(
            markup.contains("root.vim_key(\"k\")"),
            "k must move the Vim cursor"
        );
        assert!(
            markup.contains("root.vim_key(\"i\")"),
            "i must focus the composer"
        );
        assert!(
            markup.contains("root.vim_key(\"escape\")"),
            "Esc must clear focus and search"
        );
        let widgets = include_str!("../../ui/widgets.slint");
        assert!(
            widgets.contains("changed focus-request => { input.focus(); }"),
            "focus request must reach the composer"
        );
        assert!(
            markup.contains("max(msg-body.preferred-width, metadata.preferred-width,"),
            "bubble width must follow the text"
        );
        assert!(markup.contains("msg.time"), "timestamp must be rendered");
        assert!(markup.contains("msg.is-read"), "read mark must be rendered");
        assert!(
            markup.contains("min-height: 36px;"),
            "bubble height must be content-driven"
        );

        // 308 characters with no explicit newline: wrapping is entirely up to Slint.
        let long = "long words ".repeat(28);
        assert_eq!(long.len(), 308);
        assert!(!long.contains('\n'));
        let model = map_messages(&[message(&long, true, 3_661, true)]);
        assert_eq!(model.row_data(0).expect("bubble").text.as_str(), long);
    }

    #[test]
    fn window_and_panels_are_responsive() {
        let markup = include_str!("../../ui/app.slint").replace("\r\n", "\n");
        assert!(
            markup.contains("min-width: 720px;"),
            "window has a minimum width"
        );
        assert!(
            markup.contains("min-height: 480px;"),
            "window has a minimum height"
        );
        assert!(
            markup.contains("preferred-width: 900px;"),
            "initial width must be a preference, not a hard limit"
        );
        assert!(
            !markup.contains("\n    width: 900px;"),
            "root must not pin the window width"
        );
        assert!(
            !markup.contains("\n    height: 600px;"),
            "root must not pin the window height"
        );
        assert!(
            markup.contains("horizontal-stretch: 1;\n        vertical-stretch: 1;"),
            "root layout must fill the window"
        );
        assert!(
            markup.contains("horizontal-stretch: 1;\n            vertical-stretch: 1;"),
            "main panes must stretch"
        );
        assert!(
            markup.contains("vertical-stretch: 0;\n                        padding-left: 12px;"),
            "composer stays at the bottom"
        );
    }

    #[test]
    fn slint_feed_stretches_and_composer_stays_at_bottom() {
        let markup = include_str!("../../ui/app.slint").replace("\r\n", "\n");
        assert!(
            markup.contains("horizontal-stretch: 1;\n                        vertical-stretch: 1;\n                        if root.selected < 0"),
            "the message feed must take the remaining height"
        );
        assert!(
            markup.contains("content-y <=> root.feed-scroll;"),
            "auto-scroll must be wired to the feed's viewport-y alias"
        );
        assert!(
            markup.contains("feed-end.y - root.feed-spacing + root.feed-padding;"),
            "history must expose measured row height for scroll anchoring"
        );
        assert!(
            markup.contains("msg.day != \"\""),
            "day separators must be rendered in the feed"
        );
        assert!(
            markup.contains("Unread messages"),
            "unread marker must be rendered in the feed"
        );

        let widgets = include_str!("../../ui/widgets.slint");
        assert!(
            widgets.contains("min-height: root.multiline ? 64px : 42px;"),
            "the composer must not have a fixed height"
        );
    }

    #[test]
    fn slint_sidebar_has_folders_and_archive_entry() {
        let markup = include_str!("../../ui/app.slint");
        let rail = include_str!("../../ui/rail.slint");
        assert!(
            rail.contains("for f in root.folders : RailButton {"),
            "folder buttons must come from the dynamic model"
        );
        assert!(
            markup.contains("callback pick_folder(int);"),
            "folder clicks must carry a real filter id"
        );
        assert!(
            rail.contains("root.choose(-1)"),
            "archive stays a separate rail button"
        );
        assert!(markup.contains("d.is-pinned"), "pin indicator must exist");
        assert!(
            markup.contains("photo: d.photo"),
            "photo must reach the avatar widget"
        );
        assert!(
            markup.contains("text: d.date;"),
            "dialog date must be rendered"
        );
        assert!(
            markup.contains("dialog-list := ListView {"),
            "sidebar list must be identifiable for pagination"
        );
        assert!(
            markup.contains("root.dialogs_bottom_reached();"),
            "scrolling the sidebar to the bottom must request another page"
        );
    }

    #[test]
    fn old_bubble_uses_local_clock_even_when_its_preview_has_a_relative_date() {
        let mut old = message("hi", false, 1_700_000_000, true);
        old.date_label = "14.11.23".into();
        let model = map_messages(&[old]);
        let bubble = model.row_data(0).expect("bubble");
        assert_eq!(
            bubble.time.as_str(),
            date_format::format_time(1_700_000_000)
        );
    }

    #[test]
    fn rail_uses_monochrome_images_and_keeps_navigation_routes() {
        let rail = include_str!("../../ui/rail.slint");
        for icon in ["chats", "archive", "folder", "settings"] {
            assert!(rail.contains(&format!("@image-url(\"icons/{icon}.svg\")")));
        }
        assert!(rail.contains("colorize:"));
        assert!(rail.contains("root.choose(0)"));
        assert!(rail.contains("root.choose(-1)"));
        assert!(rail.contains("root.choose(f.id)"));
        assert!(rail.contains("root.open-settings()"));
    }

    #[test]
    fn ported_markup_is_accepted_by_slint() {
        let markdown = crate::utils::text_parser::format_markdown(
            "hello bold",
            &[grammers_client::tl::types::MessageEntityBold {
                offset: 6,
                length: 4,
            }
            .into()],
        );
        let message = message("hello bold", false, 0, true);
        let styled = styled_text(&MessageInfo {
            rich_text: markdown,
            ..message
        });
        assert_ne!(styled, slint::StyledText::from_plain_text("hello bold"));
    }

    #[test]
    fn malformed_markup_falls_back_to_plain_text() {
        let message = message("# heading", false, 0, true);
        let styled = styled_text(&MessageInfo {
            rich_text: "# heading".into(),
            ..message
        });
        assert_eq!(styled, slint::StyledText::from_plain_text("# heading"));
    }
}
