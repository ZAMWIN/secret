//! Fetches older messages while the worker continues handling clicks and live events.

use anyhow::Result;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinSet;

use crate::tg::client::{chat_key, get_history, History};
use crate::tg::{Client, PeerId};
use crate::ui::AppEvent;

use super::{requests, status_error, AppState, MediaResult, HISTORY_LIMIT, MAX_HISTORY};

/// A finished request, tagged with the peer and the oldest id it started from.
pub(super) struct OlderPage {
    peer: PeerId,
    offset_id: i32,
    client: Client,
    result: Result<History>,
}

/// Start at most one request, ignoring any action from a previously displayed chat.
pub(super) fn request(
    chat: String,
    state: &AppState,
    events: &UnboundedSender<AppEvent>,
    tasks: &mut JoinSet<OlderPage>,
) {
    if !tasks.is_empty() {
        return;
    }
    let request = {
        state.selected().and_then(|index| {
            let dialog = state.dialog(index)?;
            if chat_key(dialog.peer.id) != chat || state.history_exhausted {
                return None;
            }
            Some((
                state.client()?,
                dialog.peer,
                dialog.read_outbox_max_id,
                state.oldest_message_id()?,
            ))
        })
    };
    let Some((client, peer, read_marker, offset_id)) = request else {
        let _ = events.send(AppEvent::OlderPageFinished);
        return;
    };
    let _ = events.send(AppEvent::Status("Loading older messages...".into()));
    tasks.spawn(async move {
        let result = get_history(&client, &peer, read_marker, HISTORY_LIMIT, Some(offset_id)).await;
        OlderPage {
            peer: peer.id,
            offset_id,
            client,
            result,
        }
    });
}

/// Apply a result only to the chat that requested it, keeping live messages intact.
pub(super) async fn finish(
    page: OlderPage,
    state: &mut AppState,
    events: &UnboundedSender<AppEvent>,
    media: &UnboundedSender<MediaResult>,
) {
    if state.selected_peer != Some(page.peer) {
        return;
    }
    let mut history = match page.result {
        Ok(history) => history,
        Err(err) => {
            let _ = events.send(AppEvent::OlderPageFinished);
            status_error(err, events);
            return;
        }
    };
    if let Some(marker) = state
        .selected()
        .and_then(|row| state.dialog(row))
        .map(|dialog| dialog.read_outbox_max_id)
    {
        for message in &mut history.messages {
            message.is_read |= message.is_outgoing && (1..=marker).contains(&message.id);
        }
    }
    let page_len = history.messages.len();
    let added = state.prepend_history(history.messages);
    state.history_exhausted = state.messages().len() >= MAX_HISTORY
        || !has_more(page_len, state.oldest_message_id(), page.offset_id);
    let more = !state.history_exhausted;
    let total = state.messages().len();

    let added_ids = added
        .iter()
        .map(|message| message.id)
        .collect::<std::collections::HashSet<_>>();
    let indexed = added.clone();
    let _ = events.send(AppEvent::OlderMessages {
        chat: chat_key(page.peer),
        messages: added,
        more,
    });
    let _ = events.send(AppEvent::Status(format!("Loaded {total} messages")));
    let downloads = history
        .downloads
        .into_iter()
        .filter(|message| added_ids.contains(&message.id()));
    requests::queue_downloads(state, &page.client, page.peer, downloads, media);
    requests::index_messages(state, page.peer, indexed).await;
}

fn has_more(page_len: usize, oldest_id: Option<i32>, previous_offset: i32) -> bool {
    page_len == HISTORY_LIMIT && oldest_id.is_some_and(|oldest| oldest < previous_offset)
}

#[cfg(test)]
mod tests {
    use super::{has_more, HISTORY_LIMIT};

    #[test]
    fn cursor_must_advance_to_request_another_full_page() {
        assert!(has_more(HISTORY_LIMIT, Some(450), 500));
        assert!(!has_more(HISTORY_LIMIT - 1, Some(470), 500));
        assert!(!has_more(HISTORY_LIMIT, Some(500), 500));
        assert!(!has_more(0, None, 500));
    }
}
