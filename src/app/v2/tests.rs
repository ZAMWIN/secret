//! In-memory fixtures for send reconciliation and application event ordering.

use super::{event_loop, Delta, MessageKey, SendState, Store, UserAction};
use crate::transport::{ChatId, MockTg, SentText, TgEvent};
use tokio::sync::mpsc;

#[tokio::test]
async fn ui_send_precedes_a_queued_update_and_retries_with_the_same_nonce() {
    let chat = ChatId(42);
    let (actions, action_rx) = mpsc::channel(8);
    let (mock, mut requests, live) = MockTg::new();
    let (views, mut view_rx) = mpsc::unbounded_channel();
    live.send(TgEvent::NewText {
        chat,
        id: 1,
        text: "from another device".into(),
        outgoing: false,
    })
    .await
    .unwrap();
    actions
        .send(UserAction::Send {
            chat,
            text: "Hello".into(),
        })
        .await
        .unwrap();
    let worker = tokio::spawn(event_loop(mock, action_rx, views));

    let Delta::Upsert {
        message: pending, ..
    } = view_rx.recv().await.unwrap()
    else {
        panic!("expected optimistic send before live update");
    };
    let MessageKey::Local(nonce) = pending.key else {
        panic!("expected local key");
    };
    assert_eq!(pending.state, SendState::Sending);
    assert_ne!(nonce, 0);

    let Delta::Upsert {
        message: incoming, ..
    } = view_rx.recv().await.unwrap()
    else {
        panic!("expected live message");
    };
    assert_eq!(incoming.key, MessageKey::Server(1));
    let first = requests.recv().await.unwrap();
    assert_eq!(first.text.random_id, nonce);
    first.reply.send(Err("offline".into())).unwrap();

    let Delta::Upsert {
        message: failed, ..
    } = view_rx.recv().await.unwrap()
    else {
        panic!("expected failed send to remain in history");
    };
    assert_eq!(failed.state, SendState::Failed);
    actions
        .send(UserAction::Retry { chat, nonce })
        .await
        .unwrap();
    assert!(matches!(view_rx.recv().await, Some(Delta::Upsert { .. })));
    let second = requests.recv().await.unwrap();
    assert_eq!(second.text, first.text);
    second.reply.send(Ok(2)).unwrap();
    assert!(
        matches!(view_rx.recv().await, Some(Delta::Confirm { nonce: acknowledged, id: 2, .. }) if acknowledged == nonce)
    );
    actions.send(UserAction::OpenChat(chat)).await.unwrap();
    let Delta::History {
        chat: selected,
        messages,
    } = view_rx.recv().await.unwrap()
    else {
        panic!("expected a history snapshot for navigation");
    };
    assert_eq!(selected, chat);
    assert_eq!(
        messages.iter().map(|row| row.key).collect::<Vec<_>>(),
        [MessageKey::Server(2), MessageKey::Server(1)]
    );
    drop(actions);
    worker.await.unwrap();
}

#[test]
fn live_echo_before_ack_merges_without_a_text_heuristic() {
    let mut store = Store::default();
    let chat = ChatId(1);
    for random_id in [123, 456] {
        store.start(&SentText {
            chat,
            random_id,
            text: "identical".into(),
        });
    }
    store.apply(TgEvent::NewText {
        chat,
        id: 8,
        text: "identical".into(),
        outgoing: true,
    });
    store.apply(TgEvent::MessageId { nonce: 456, id: 8 });
    assert_eq!(store.messages(chat).len(), 2);
    assert_eq!(store.messages(chat)[0].key, MessageKey::Local(123));
    assert_eq!(store.messages(chat)[1].key, MessageKey::Server(8));
    assert!(store
        .apply(TgEvent::MessageId { nonce: 456, id: 8 })
        .is_none());
}

#[test]
fn failed_message_can_be_dismissed_but_sending_message_cannot() {
    let mut store = Store::default();
    let chat = ChatId(1);
    store.start(&SentText {
        chat,
        random_id: 2,
        text: "draft".into(),
    });
    assert!(store.remove_failed(chat, 2).is_none());
    store.fail(chat, 2);
    assert_eq!(
        store.remove_failed(chat, 2),
        Some(Delta::Remove {
            chat,
            key: MessageKey::Local(2)
        })
    );
    assert!(store.messages(chat).is_empty());
}
