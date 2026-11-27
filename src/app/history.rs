//! Fetches older messages while the worker continues handling clicks and live events.

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::{mpsc::UnboundedSender, RwLock};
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
pub(super) async fn request(
    chat: String,
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
    tasks: &mut JoinSet<OlderPage>,
) {
    if !tasks.is_empty() {
        return;
    }
    let request = {
        let guard = state.read().await;
        guard.selected().and_then(|index| {
            let dialog = guard.dialog(index)?;
            if chat_key(dialog.peer.id) != chat || guard.history_exhausted {
                return None;
            }
            Some((
                guard.client()?,
                dialog.peer,
                dialog.read_outbox_max_id,
                guard.oldest_message_id()?,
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
    state: &Arc<RwLock<AppState>>,
    events: &UnboundedSender<AppEvent>,
    media: &UnboundedSender<MediaResult>,
) {
    let mut guard = state.write().await;
    if guard.selected_peer != Some(page.peer) {
        return;
    }
    let history = match page.result {
        Ok(history) => history,
        Err(err) => {
            let _ = events.send(AppEvent::OlderPageFinished);
            status_error(err, events);
            return;
        }
    };
    let page_len = history.messages.len();
    let added = guard.prepend_history(history.messages);
    guard.history_exhausted = guard.messages().len() >= MAX_HISTORY
        || !has_more(page_len, guard.oldest_message_id(), page.offset_id);
    let more = !guard.history_exhausted;
    let total = guard.messages().len();
    drop(guard);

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
    requests::queue_downloads(state, &page.client, page.peer, downloads, media).await;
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
