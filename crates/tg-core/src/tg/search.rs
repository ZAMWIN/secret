//! Search helpers built on grammers' server-side search iterators.
//!
//! Global results are plain snapshots carrying enough data to open the chat;
//! in-chat results reuse the normal [`MessageInfo`] model so the feed can
//! render them without a second mapping path.

use anyhow::{Context as _, Result};
use grammers_client::client::{GlobalSearchIter, SearchIter};
use grammers_client::peer::{Peer, User};
use grammers_client::session::types::{PeerId, PeerRef};
use grammers_client::{tl, Client};

use super::client::{message_info, DialogKind};
use super::MessageInfo;

/// One global search result, with the peer needed to open its chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// Chat title, or an empty string when Telegram does not provide one.
    pub title: String,
    /// Preview of the matching message.
    pub preview: String,
    /// Reference used to request this chat's history.
    pub peer: PeerRef,
    /// A message result points to a specific bubble; a peer result opens the chat.
    pub message_id: Option<i32>,
    pub kind: DialogKind,
}

const PAGE_SIZE: usize = 30;

pub struct GlobalCursor(GlobalSearchIter);

impl GlobalCursor {
    #[must_use]
    pub fn new(client: &Client, query: &str) -> Self {
        Self(client.search_all_messages().query(query))
    }

    ///
    /// # Errors
    /// Returns an error when fetching the next page fails.
    pub async fn page(&mut self) -> Result<(Vec<SearchHit>, bool)> {
        let mut hits = Vec::with_capacity(PAGE_SIZE);
        for _ in 0..PAGE_SIZE {
            let Some(message) = self.0.next().await.context("global search")? else {
                return Ok((hits, false));
            };
            let Ok(Some(peer)) = message.peer_ref().await else {
                continue;
            };
            hits.push(SearchHit {
                title: message
                    .peer()
                    .and_then(|peer| peer.name())
                    .unwrap_or_default()
                    .to_owned(),
                preview: message.text().to_owned(),
                peer,
                message_id: Some(message.id()),
                kind: message.peer().map_or(DialogKind::User, DialogKind::of),
            });
        }
        Ok((hits, true))
    }
}

pub struct ChatCursor(SearchIter);

impl ChatCursor {
    #[must_use]
    pub fn new(client: &Client, peer: PeerRef, query: &str) -> Self {
        Self(client.search_messages(peer).query(query))
    }

    ///
    /// # Errors
    /// Returns an error when fetching the next page fails.
    pub async fn page(&mut self) -> Result<(Vec<MessageInfo>, bool)> {
        let mut hits = Vec::with_capacity(PAGE_SIZE);
        for _ in 0..PAGE_SIZE {
            let Some(message) = self.0.next().await.context("chat search")? else {
                return Ok((hits, false));
            };
            hits.push(message_info(&message, 0));
        }
        Ok((hits, true))
    }
}

/// Find Telegram peers by name or public username.
///
/// # Errors
/// Returns the error from the peer search request.
pub async fn search_peers(client: &Client, query: &str) -> Result<Vec<SearchHit>> {
    let rpc = tl::functions::contacts::Search {
        broadcasts: false,
        bots: false,
        q: query.trim_start_matches('@').to_owned(),
        limit: i32::try_from(PAGE_SIZE)?,
    };
    let tl::enums::contacts::Found::Found(found) =
        client.invoke(&rpc).await.context("search peers")?;
    let users = found
        .users
        .into_iter()
        .map(|user| Peer::User(User::from_raw(client, user)));
    let chats = found
        .chats
        .into_iter()
        .map(|chat| Peer::from_raw(client, chat));
    let mut peers: std::collections::HashMap<_, _> =
        users.chain(chats).map(|peer| (peer.id(), peer)).collect();
    let mut hits = Vec::new();
    for raw in found.my_results.into_iter().chain(found.results) {
        let Some(peer) = peers.remove(&PeerId::from(raw)) else {
            continue;
        };
        let Ok(Some(reference)) = peer.to_ref().await else {
            continue;
        };
        hits.push(SearchHit {
            title: peer.name().unwrap_or_default().to_owned(),
            preview: peer
                .username()
                .map_or_else(|| "Conversation".to_owned(), |name| format!("@{name}")),
            peer: reference,
            message_id: None,
            kind: DialogKind::of(&peer),
        });
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::SearchHit;

    #[test]
    fn search_hit_keeps_the_peer_for_opening_the_chat() {
        // The struct is data-only; this pins the field names used by the app.
        let hit = SearchHit {
            title: "Alice".into(),
            preview: "hello".into(),
            peer: grammers_client::session::types::PeerRef {
                id: grammers_client::session::types::PeerId::user(1).expect("valid user"),
                auth: grammers_client::session::types::PeerAuth::default(),
            },
            message_id: Some(42),
            kind: super::DialogKind::default(),
        };
        assert_eq!(hit.title, "Alice");
        assert_eq!(hit.preview, "hello");
    }
}
