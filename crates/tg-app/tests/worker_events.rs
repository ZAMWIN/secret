//! Worker event ordering and resource lifetime with in-process fixtures.
use tg_app::{mock::MockTg, model::Preview, Delta, LiveEvent, State, UserAction, Worker};
use tokio::sync::mpsc;

#[tokio::test]
async fn delayed_new_message_respects_server_snapshot() {
    let mock = MockTg::new();
    let (tx, rx) = mpsc::unbounded_channel();
    let (out, mut deltas) = mpsc::unbounded_channel();
    let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
    let task = tokio::spawn(async move { worker.run().await });
    tx.send(UserAction::Bootstrap).unwrap();
    let mut state = State::new();
    loop {
        let delta = deltas.recv().await.unwrap();
        let loaded = matches!(delta, Delta::Loading(false));
        state.apply(delta);
        if loaded {
            break;
        }
    }
    let chat_id = if state.selected == Some(11) { 10 } else { 11 };
    assert!(state.chats.iter().any(|c| c.id == chat_id));
    mock.emit(LiveEvent::ChatReadInbox {
        chat_id,
        unread_count: 1,
    });
    mock.emit(LiveEvent::ChatLastMessage {
        chat_id,
        preview: Preview::Text("newer".into()),
        date: i64::MAX / 2,
        preview_outgoing: false,
        positions: vec![],
    });
    let other = MockTg::new();
    let mut incoming = other.subscribe();
    let _ = other.incoming(chat_id, "older");
    let LiveEvent::NewMessage(message) = incoming.recv().await.unwrap() else {
        unreachable!()
    };
    mock.emit(LiveEvent::FeedMessage(message));
    mock.emit(LiveEvent::Disconnected("end".into()));
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while let Some(delta) = deltas.recv().await {
            if matches!(&delta, Delta::Status(tg_app::delta::Status::Error(e)) if e == "end") {
                break;
            }
            state.apply(delta);
        }
    })
    .await
    .unwrap();
    task.abort();
    let row = state.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(
        (row.unread, &row.preview),
        (1, &Preview::Text("newer".into()))
    );
}

#[tokio::test]
async fn async_406_should_remain_silent() {
    let mock = MockTg::new();
    let (_tx, rx) = mpsc::unbounded_channel();
    let (out, mut deltas) = mpsc::unbounded_channel();
    let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
    mock.emit(LiveEvent::SendFailed {
        random_id: 42,
        code: 406,
        error: "fixture".into(),
    });
    mock.emit(LiveEvent::Disconnected("end".into()));
    let task = tokio::spawn(async move { worker.run().await });
    let first = deltas.recv().await.unwrap();
    task.abort();
    assert!(!matches!(&first, Delta::Toast(_)), "{first:?}");
}

#[tokio::test]
async fn stopping_worker_releases_mock() {
    let mock = MockTg::new();
    let mut observer = mock.subscribe();
    let (tx, rx) = mpsc::unbounded_channel();
    let (out, mut deltas) = mpsc::unbounded_channel();
    let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
    drop(mock);
    let task = tokio::spawn(async move { worker.run().await });
    tx.send(UserAction::Bootstrap).unwrap();
    while !matches!(deltas.recv().await.unwrap(), Delta::Loading(false)) {}
    drop(tx);
    task.await.unwrap();
    let closed = tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while observer.recv().await.is_ok() {}
    })
    .await;
    assert!(closed.is_ok(), "client still held after worker exit");
}
