//! Search helpers built on grammers' server-side search iterators.
//!
//! Global results are plain snapshots carrying enough data to open the chat;
//! in-chat results reuse the normal [`MessageInfo`] model so the feed can
//! render them without a second mapping path.

use anyhow::{Context as _, Result};
use grammers_client::session::types::PeerRef;
use grammers_client::Client;

use super::client::message_info;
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
}

/// Search across every chat, newest matches first.
///
/// # Errors
///
/// Returns an error when the search request fails.
pub async fn search_global(client: &Client, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    let mut iter = client.search_all_messages().query(query).limit(limit);
    let mut hits = Vec::new();
    while let Some(message) = iter.next().await.context("global search")? {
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
        });
    }
    Ok(hits)
}

/// Search inside one chat, newest matches first.
///
/// # Errors
///
/// Returns an error when the search request fails.
pub async fn search_in_chat(
    client: &Client,
    peer: PeerRef,
    query: &str,
    limit: usize,
) -> Result<Vec<MessageInfo>> {
    let mut iter = client.search_messages(peer).query(query).limit(limit);
    let mut result = Vec::new();
    while let Some(message) = iter.next().await.context("chat search")? {
        result.push(message_info(&message, 0));
    }
    Ok(result)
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
        };
        assert_eq!(hit.title, "Alice");
        assert_eq!(hit.preview, "hello");
    }
}
