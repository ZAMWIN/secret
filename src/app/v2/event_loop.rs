//! Prioritize UI actions, execute RPCs in jobs, and apply results in one place.

use std::sync::Arc;

use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::{Delta, Store};
use crate::transport::{ChatId, SentText, TgClient, TgEvent};

/// Commands from the UI keyed by chat and message rather than row index.
#[derive(Debug)]
pub enum UserAction {
    OpenChat(ChatId),
    Send { chat: ChatId, text: String },
    Retry { chat: ChatId, nonce: i64 },
    RemoveFailed { chat: ChatId, nonce: i64 },
}

/// Own all mutation and run until UI actions or view delivery are closed.
pub async fn event_loop<T: TgClient>(
    mut tg: T,
    mut actions: mpsc::Receiver<UserAction>,
    views: mpsc::UnboundedSender<Delta>,
) {
    let mut live = tg.take_events();
    let tg = Arc::new(tg);
    let mut store = Store::default();
    let mut sends = JoinSet::new();
    while !views.is_closed() {
        let delta = tokio::select! {
            biased;
            action = actions.recv() => {
                let Some(action) = action else { break };
                handle(action, &mut store, &tg, &mut sends)
            }
            result = sends.join_next(), if !sends.is_empty() => match result {
                Some(Ok((chat, nonce, id))) => match id {
                    Some(id) if id > 0 => store.apply(TgEvent::MessageId { nonce, id }),
                    _ => store.fail(chat, nonce),
                },
                _ => None,
            },
            event = receive(&mut live) => match event {
                Some(event) => store.apply(event),
                None => {
                    live = None;
                    store.apply(TgEvent::Offline)
                }
            },
            () = views.closed() => break,
        };
        if let Some(delta) = delta {
            if views.send(delta).is_err() {
                break;
            }
        }
    }
}

async fn receive(events: &mut Option<mpsc::Receiver<TgEvent>>) -> Option<TgEvent> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

fn handle<T: TgClient>(
    action: UserAction,
    store: &mut Store,
    tg: &Arc<T>,
    sends: &mut JoinSet<(ChatId, i64, Option<i32>)>,
) -> Option<Delta> {
    let send = match action {
        UserAction::OpenChat(chat) => {
            return Some(Delta::History {
                chat,
                messages: store.messages(chat).to_vec(),
            })
        }
        UserAction::Send { chat, text } if !text.trim().is_empty() => {
            let random_id = std::iter::repeat_with(rand::random)
                .find(|nonce| *nonce != 0 && !store.has_nonce(*nonce))?;
            SentText {
                chat,
                text,
                random_id,
            }
        }
        UserAction::Retry { chat, nonce } => store.retry(chat, nonce)?,
        UserAction::RemoveFailed { chat, nonce } => return store.remove_failed(chat, nonce),
        _ => return None,
    };
    let delta = store.start(&send);
    let tg = Arc::clone(tg);
    sends.spawn(async move {
        let (chat, nonce) = (send.chat, send.random_id);
        let id = tg.send(send).await.ok();
        (chat, nonce, id)
    });
    Some(delta)
}

#[cfg(test)]
mod tests {
    use super::{event_loop, UserAction};
    use crate::transport::{ChatId, MockTg};
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn whitespace_does_not_create_a_request() {
        let (actions, receive) = mpsc::channel(1);
        let (tg, mut requests, _live) = MockTg::new();
        let (views, mut view) = mpsc::unbounded_channel();
        actions
            .send(UserAction::Send {
                chat: ChatId(1),
                text: " \n ".into(),
            })
            .await
            .unwrap();
        drop(actions);
        event_loop(tg, receive, views).await;
        assert!(requests.recv().await.is_none());
        assert!(view.recv().await.is_none());
    }
}
