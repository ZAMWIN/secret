//! Merge local and Telegram search pages by message identity.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tokio::task::JoinSet;

use crate::tg::local_index::LocalIndex;
use crate::tg::search::{ChatCursor, GlobalCursor, SearchHit};
use crate::tg::{Client, MessageInfo, PeerId};

const DEBOUNCE: Duration = Duration::from_millis(250);

const MAX_RESULTS: usize = 250;

pub(super) fn append_global(
    results: &mut Vec<SearchHit>,
    items: Vec<SearchHit>,
    more: bool,
) -> bool {
    for item in items {
        if results.len() == MAX_RESULTS {
            break;
        }
        if !results
            .iter()
            .any(|hit| hit.peer.id == item.peer.id && hit.message_id == item.message_id)
        {
            results.push(item);
        }
    }
    more && results.len() < MAX_RESULTS
}

pub(super) struct Page<C, T> {
    cursor: Option<C>,
    pub(super) items: Vec<T>,
}

type GlobalPage = Page<GlobalCursor, SearchHit>;
type ChatPage = (PeerId, Page<ChatCursor, MessageInfo>);

#[derive(Default)]
pub(super) struct Search {
    pub(super) global: JoinSet<Result<GlobalPage>>,
    pub(super) chat: JoinSet<Result<ChatPage>>,
    global_cursor: Option<GlobalCursor>,
    chat_cursor: Option<(PeerId, ChatCursor)>,
    chat_results: Vec<MessageInfo>,
    chat_query: Option<(PeerId, String)>,
}

impl Search {
    pub(super) fn chat_results(&self) -> &[MessageInfo] {
        &self.chat_results
    }

    pub(super) fn clear_global(&mut self) {
        self.global = JoinSet::new();
        self.global_cursor = None;
    }

    pub(super) fn clear_chat(&mut self) {
        self.chat = JoinSet::new();
        self.chat_cursor = None;
        self.chat_results.clear();
        self.chat_query = None;
    }

    pub(super) fn start_global(&mut self, client: Client, query: String) {
        self.global.spawn(async move {
            tokio::time::sleep(DEBOUNCE).await;
            let mut cursor = GlobalCursor::new(&client, &query);
            let (peers, messages) = tokio::join!(
                crate::tg::search::search_peers(&client, &query),
                cursor.page()
            );
            let mut items = peers.unwrap_or_default();
            let (mut messages, more) = match messages {
                Ok(page) => page,
                Err(err) if items.is_empty() => return Err(err),
                Err(_) => (Vec::new(), false),
            };
            items.append(&mut messages);
            Ok(Page {
                cursor: more.then_some(cursor),
                items,
            })
        });
    }

    pub(super) fn more_global(&mut self) {
        if let Some(mut cursor) = self.global_cursor.take() {
            self.global.spawn(async move {
                let (items, more) = cursor.page().await?;
                Ok(Page {
                    cursor: more.then_some(cursor),
                    items,
                })
            });
        }
    }

    pub(super) fn finish_global(&mut self, page: GlobalPage) -> (Vec<SearchHit>, bool) {
        self.global_cursor = page.cursor;
        (page.items, self.global_cursor.is_some())
    }

    pub(super) fn start_chat(
        &mut self,
        peer: grammers_client::session::types::PeerRef,
        client: Client,
        index: Option<Arc<LocalIndex>>,
        query: String,
    ) {
        self.chat_query = Some((peer.id, query.clone()));
        self.chat.spawn(async move {
            tokio::time::sleep(DEBOUNCE).await;
            let mut cursor = ChatCursor::new(&client, peer, &query);
            let local = async {
                let Some(index) = index else {
                    return Vec::new();
                };
                tokio::task::spawn_blocking(move || index.search(peer.id, &query, MAX_RESULTS))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            };
            let (local, remote) = tokio::join!(local, cursor.page());
            let (remote, more) = match remote {
                Ok(page) => page,
                Err(err) if local.is_empty() => return Err(err),
                Err(_) => (Vec::new(), false),
            };
            let items = merge(local, remote);
            Ok((
                peer.id,
                Page {
                    cursor: more.then_some(cursor),
                    items,
                },
            ))
        });
    }

    pub(super) async fn refresh_chat(
        &mut self,
        state: &tokio::sync::RwLock<super::AppState>,
        events: &tokio::sync::mpsc::UnboundedSender<crate::ui::AppEvent>,
    ) {
        let Some((peer, query)) = self.chat_query.clone() else {
            return;
        };
        let guard = state.read().await;
        if guard.selected_peer != Some(peer) {
            return;
        }
        let Some((client, dialog)) = guard
            .client()
            .zip(guard.selected().and_then(|index| guard.dialog(index)))
        else {
            return;
        };
        self.clear_chat();
        let _ = events.send(crate::ui::AppEvent::ChatSearchPending(true));
        self.start_chat(dialog.peer, client, guard.local_index.clone(), query);
    }

    pub(super) fn more_chat(&mut self, peer: Option<PeerId>) {
        if self
            .chat_cursor
            .as_ref()
            .is_some_and(|(current, _)| Some(*current) == peer)
        {
            if let Some((peer, mut cursor)) = self.chat_cursor.take() {
                self.chat.spawn(async move {
                    let (items, more) = cursor.page().await?;
                    Ok((
                        peer,
                        Page {
                            cursor: more.then_some(cursor),
                            items,
                        },
                    ))
                });
            }
        }
    }

    pub(super) fn finish_chat(
        &mut self,
        peer: PeerId,
        page: Page<ChatCursor, MessageInfo>,
    ) -> (Vec<MessageInfo>, bool) {
        self.chat_results = merge(std::mem::take(&mut self.chat_results), page.items);
        self.chat_cursor = page
            .cursor
            .map(|cursor| (peer, cursor))
            .filter(|_| self.chat_results.len() < MAX_RESULTS);
        (self.chat_results.clone(), self.chat_cursor.is_some())
    }
}

fn merge(local: Vec<MessageInfo>, remote: Vec<MessageInfo>) -> Vec<MessageInfo> {
    let messages: HashMap<_, _> = local
        .into_iter()
        .chain(remote)
        .map(|message| (message.id, message))
        .collect();
    let mut messages: Vec<_> = messages.into_values().collect();
    messages.sort_unstable_by_key(|message| std::cmp::Reverse((message.date, message.id)));
    messages.truncate(MAX_RESULTS);
    messages
}

#[cfg(test)]
mod tests {
    use super::merge;
    use crate::tg::client::{optimistic_message, MessageInfo};

    fn message(id: i32, date: i32, text: &str) -> MessageInfo {
        let mut message = optimistic_message(text, 55);
        message.id = id;
        message.date = date;
        message
    }

    #[test]
    fn search_keeps_local_and_server_only_hits_and_prefers_server_on_overlap() {
        let local = vec![message(1, 1, "local"), message(2, 2, "old")];
        let remote = vec![message(2, 2, "new"), message(4, 4, "server")];
        let result = merge(local, remote);
        assert_eq!(
            result.iter().map(|item| item.id).collect::<Vec<_>>(),
            [4, 2, 1]
        );
        assert_eq!(result[1].text, "new");
    }
}
