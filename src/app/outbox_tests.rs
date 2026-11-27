//! Exercise the desktop outbox and its Store with an in-process transport.

use crate::tg::transport::MockTg;
use anyhow::{Context as _, Result};
use tg_rs::text_send::Acknowledgement;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::{outbox, tests::dialog, AppState};

#[tokio::test]
async fn desktop_retry_preserves_nonce_and_reconciles_an_early_live_echo() -> Result<()> {
    let (mock, mut requests) = MockTg::new();
    let (events, _views) = mpsc::unbounded_channel();
    let mut jobs = JoinSet::new();
    let mut store = AppState::default();
    let dialog = dialog(42, "Fixture chat");
    let peer = dialog.peer;
    let key = crate::tg::client::chat_key(peer.id);
    store.set_dialogs(vec![dialog]);
    store.set_open(0, peer.id, Vec::new());

    outbox::start(
        mock.clone(),
        &key,
        outbox::Text::New {
            body: "Hello",
            reply_to: Some(7),
        },
        &mut store,
        &events,
        &mut jobs,
    )?;
    let first = requests.recv().await.context("first request")?;
    let pending = store.messages().first().context("optimistic row")?.clone();
    assert_eq!(first.text.random_id, pending.random_id);
    assert_eq!(first.text.reply_to, Some(7));
    first
        .reply
        .send(Err("offline".into()))
        .map_err(|_| anyhow::anyhow!("send job closed"))?;
    let result = jobs.join_next().await.context("job ended")??;
    outbox::finish(result, &mut store, &events).await;
    assert!(store.messages()[0].failed);

    outbox::start(
        mock,
        &key,
        outbox::Text::Retry(pending.id),
        &mut store,
        &events,
        &mut jobs,
    )?;
    let retry = requests.recv().await.context("retry request")?;
    assert_eq!(retry.text, first.text);
    let mut echo = pending;
    echo.id = 10;
    echo.random_id = 0;
    store.apply_message(peer.id, &echo);
    retry
        .reply
        .send(Ok(Acknowledgement { id: 10, date: None }))
        .map_err(|_| anyhow::anyhow!("send job closed"))?;
    let result = jobs.join_next().await.context("retry ended")??;
    outbox::finish(result, &mut store, &events).await;
    assert_eq!(store.messages().len(), 1);
    assert_eq!(store.messages()[0].id, 10);
    assert!(!store.messages()[0].failed);
    Ok(())
}
