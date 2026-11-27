//! Round-trip tests for the in-memory Tantivy index.

use super::LocalIndex;
use crate::tg::MessageInfo;

fn message(id: i32, text: &str) -> MessageInfo {
    MessageInfo {
        text: text.into(),
        rich_text: text.into(),
        is_outgoing: false,
        date: 0,
        date_label: String::new(),
        id,
        random_id: 0,
        sent_at_ms: 0,
        is_read: true,
        media: None,
        media_path: None,
    }
}

#[test]
fn indexing_searching_and_deleting_round_trips() {
    let index = LocalIndex::new().expect("in-memory index");
    index.add(&message(1, "hello rust")).expect("index first");
    index
        .add(&message(2, "goodbye world"))
        .expect("index second");
    index
        .add(&message(-3, "optimistic draft"))
        .expect("skip optimistic");

    assert_eq!(index.search("rust", 10).expect("search rust"), vec![1]);
    let both = index.search("hello OR world", 10).expect("search both");
    assert_eq!(both.len(), 2);

    index.remove(1);
    assert!(index
        .search("rust", 10)
        .expect("search after delete")
        .is_empty());
}

#[test]
fn malformed_query_does_not_panic() {
    let index = LocalIndex::new().expect("in-memory index");
    index.add(&message(7, "plain text")).expect("index");
    assert!(index.search("", 10).is_ok());
}
