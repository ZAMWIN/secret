//! Round-trip tests for the in-memory Tantivy index.

use super::LocalIndex;
use crate::tg::MessageInfo;
use crate::tg::PeerId;

fn message(id: i32, text: &str) -> MessageInfo {
    MessageInfo {
        text: text.into(),
        rich_text: text.into(),
        is_outgoing: false,
        sender: None,
        date: 0,
        date_label: String::new(),
        id,
        random_id: 0,
        reply_to: None,
        failed: false,
        sent_at_ms: 0,
        is_read: true,
        media: None,
        media_path: None,
    }
}

#[test]
fn indexing_searching_and_deleting_round_trips() {
    let index = LocalIndex::new().expect("in-memory index");
    let peer = PeerId::user(1).expect("test peer");
    let other = PeerId::user(2).expect("another peer");
    index
        .remember(
            peer,
            vec![
                message(1, "hello rust"),
                message(2, "goodbye world"),
                message(-3, "optimistic draft"),
            ],
        )
        .expect("index first chat");
    index
        .remember(other, vec![message(1, "hello rust")])
        .expect("index second chat with the same message ID");

    assert_eq!(
        index.search(peer, "rust", 10).expect("search rust")[0].id,
        1
    );
    let both = index
        .search(peer, "hello OR world", 10)
        .expect("search both");
    assert_eq!(both.len(), 2);

    index
        .remember(peer, vec![message(1, "edited")])
        .expect("replace old text");
    assert!(index
        .search(peer, "rust", 10)
        .expect("search after edit")
        .is_empty());
    index.remove(peer, 1).expect("delete edited message");
    assert!(index
        .search(peer, "edited", 10)
        .expect("search after delete")
        .is_empty());
    assert_eq!(
        index
            .search(other, "rust", 10)
            .expect("other chat remains")
            .len(),
        1
    );
}

#[test]
fn malformed_query_does_not_panic() {
    let index = LocalIndex::new().expect("in-memory index");
    let peer = PeerId::user(1).expect("test peer");
    index
        .remember(peer, vec![message(7, "plain text")])
        .expect("index");
    assert!(index.search(peer, "", 10).is_ok());
}

#[test]
fn live_deletions_do_not_cross_channel_boundaries() {
    use crate::tg::updates::DeleteScope;

    let index = LocalIndex::new().expect("in-memory index");
    let user = PeerId::user(1).expect("test peer");
    let channel = PeerId::channel(1).expect("test channel");
    for peer in [user, channel] {
        index
            .remember(peer, vec![message(7, "shared")])
            .expect("index");
    }
    index
        .remove_deleted(DeleteScope::NonChannel, &[7])
        .expect("delete user message");
    assert!(index
        .search(user, "shared", 10)
        .expect("user results")
        .is_empty());
    assert_eq!(
        index
            .search(channel, "shared", 10)
            .expect("channel results")
            .len(),
        1
    );
    index
        .remove_deleted(DeleteScope::Channel(channel), &[7])
        .expect("delete channel message");
    assert!(index
        .search(channel, "shared", 10)
        .expect("channel results")
        .is_empty());
}
