//! Telegram folder matching, pin order, and unread totals.

use crate::tg::client::{DialogKind, FolderInfo};
use crate::tg::{DialogInfo, PeerId};

use super::{AppState, ALL_FOLDER_ID, ARCHIVE_FOLDER_ID};

pub(super) fn filter_peer(peer: PeerId, dialog: &DialogInfo) -> bool {
    peer == dialog.peer.id || (peer == PeerId::self_user() && dialog.kind == DialogKind::Saved)
}

pub(super) fn matches_folder(folder: &FolderInfo, dialog: &DialogInfo) -> bool {
    if folder
        .exclude_peers
        .iter()
        .any(|peer| filter_peer(*peer, dialog))
    {
        return false;
    }
    if folder
        .pinned_peers
        .iter()
        .chain(&folder.include_peers)
        .any(|peer| filter_peer(*peer, dialog))
    {
        return true;
    }
    let category = match dialog.kind {
        DialogKind::Contact | DialogKind::Saved => folder.contacts,
        DialogKind::User => folder.non_contacts,
        DialogKind::Bot => folder.bots,
        DialogKind::Group => folder.groups,
        DialogKind::Channel => folder.broadcasts,
    };
    category
        && !(folder.exclude_archived && dialog.is_archived)
        && !(folder.exclude_muted && dialog.muted)
        && !(folder.exclude_read && dialog.unread_count == 0 && !dialog.unread_mark)
}

pub(super) fn unread_totals(state: &AppState) -> (i32, i32, Vec<(i32, i32)>) {
    let mut inbox: i32 = 0;
    let mut archive: i32 = 0;
    let mut folders: Vec<_> = state
        .folders
        .iter()
        .filter(|folder| folder.id > ALL_FOLDER_ID)
        .map(|folder| (folder, 0i32))
        .collect();
    for dialog in &state.dialogs {
        let total = dialog.unread_count.max(i32::from(dialog.unread_mark));
        if total == 0 {
            continue;
        }
        let main = if dialog.is_archived {
            &mut archive
        } else {
            &mut inbox
        };
        *main = main.saturating_add(total);
        for (folder, count) in &mut folders {
            if matches_folder(folder, dialog) {
                *count = count.saturating_add(total);
            }
        }
    }
    (
        inbox,
        archive,
        folders
            .into_iter()
            .map(|(folder, count)| (folder.id, count))
            .collect(),
    )
}

pub(super) fn is_custom_folder(folder: i32) -> bool {
    folder != ALL_FOLDER_ID && folder != ARCHIVE_FOLDER_ID
}

pub(super) fn pinned(folder: &FolderInfo, dialog: &DialogInfo) -> bool {
    folder
        .pinned_peers
        .iter()
        .any(|peer| filter_peer(*peer, dialog))
}

/// Account-wide counts are computed only after the dialog cache changed.
pub(super) fn publish_unread(
    state: &mut AppState,
    events: &tokio::sync::mpsc::UnboundedSender<crate::ui::AppEvent>,
) {
    if std::mem::take(&mut state.unread_dirty) {
        let (inbox, archive, folders) = unread_totals(state);
        let _ = events.send(crate::ui::AppEvent::UnreadTotals {
            inbox,
            archive,
            folders,
        });
    }
}

pub(super) fn clear_unread(
    state: &mut AppState,
    peer: PeerId,
    previous_index: Option<usize>,
    events: &tokio::sync::mpsc::UnboundedSender<crate::ui::AppEvent>,
) {
    use crate::ui::AppEvent;
    state.clear_unread(peer);
    let Some(index) = previous_index else { return };
    let _ = events.send(AppEvent::UnreadCleared { index });
    if !state.visible_dialogs().any(|dialog| dialog.peer.id == peer) {
        state.resolve_visible_selected();
        if state.selected().is_none() && state.selected_peer.is_some() {
            state.close_chat();
        }
        let _ = events.send(AppEvent::Dialogs(state.dialog_snapshot()));
        let _ = events.send(AppEvent::Selected(
            state.selected().map_or(-1, |index| index as i32),
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::app::{tests::dialog, AppState};
    use crate::tg::client::{DialogKind, FolderInfo};
    use crate::tg::PeerId;

    #[test]
    fn explicit_includes_and_pins_join_category_matches_without_matching_every_user_as_self() {
        let mut contact = dialog(1, "Contact");
        contact.kind = DialogKind::Contact;
        let stranger = dialog(2, "Stranger");
        let mut muted = dialog(3, "Muted");
        muted.kind = DialogKind::Contact;
        muted.muted = true;
        let mut saved = dialog(4, "Saved");
        saved.kind = DialogKind::Saved;
        let mut state = AppState::default();
        state.set_dialogs(vec![contact, stranger, muted, saved]);
        state.set_folders(vec![FolderInfo {
            id: 4,
            contacts: true,
            exclude_muted: true,
            pinned_peers: vec![PeerId::self_user(), PeerId::user(3).unwrap()],
            ..FolderInfo::default()
        }]);
        state.set_folder_id(4);
        let visible: Vec<_> = state
            .visible_dialogs()
            .map(|dialog| dialog.title.as_str())
            .collect();
        assert_eq!(visible, ["Saved", "Muted", "Contact"]);
    }

    #[test]
    fn unread_totals_split_archive_and_apply_each_folder_filter() {
        let mut first = dialog(1, "Work");
        first.unread_count = 5;
        let mut second = dialog(2, "Old");
        second.unread_count = 3;
        second.is_archived = true;
        let mut state = AppState::default();
        state.set_dialogs(vec![first, second]);
        state.set_folders(vec![FolderInfo {
            id: 4,
            include_peers: vec![PeerId::user(2).unwrap()],
            ..FolderInfo::default()
        }]);
        assert_eq!(super::unread_totals(&state), (5, 3, vec![(4, 3)]));
    }
}
