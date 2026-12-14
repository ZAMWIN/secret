//! Shared `MTProto` text send with an application-owned idempotency key.

use anyhow::{Context as _, Result};
use grammers_client::{session::types::PeerRef, tl, Client};

/// The accepted Telegram ID and server date when the response supplies one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acknowledgement {
    pub id: i32,
    pub date: Option<i32>,
}

/// Invoke a text send with the same caller-provided nonce on every retry.
///
/// # Errors
///
/// Returns an invocation error or an error when the response lacks an ID for
/// this send. A transport failure does not establish that Telegram rejected it.
pub async fn send(
    client: &Client,
    peer: PeerRef,
    message: String,
    random_id: i64,
    reply_to: Option<i32>,
) -> Result<Acknowledgement> {
    let rpc = tl::functions::messages::SendMessage {
        no_webpage: false,
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer: peer.into(),
        reply_to: reply_to.map(|reply_to_msg_id| {
            tl::types::InputReplyToMessage {
                reply_to_msg_id,
                top_msg_id: None,
                reply_to_peer_id: None,
                quote_text: None,
                quote_entities: None,
                quote_offset: None,
                monoforum_peer_id: None,
                todo_item_id: None,
                poll_option: None,
                quote_rich: None,
            }
            .into()
        }),
        message,
        random_id,
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
        rich_message: None,
    };
    let updates = client.invoke(&rpc).await.context("send text")?;
    acknowledgement(updates, random_id)
        .filter(|ack| ack.id > 0)
        .context("send acknowledgement did not contain a message ID")
}

fn acknowledgement(updates: tl::enums::Updates, nonce: i64) -> Option<Acknowledgement> {
    let (updates, date) = match updates {
        tl::enums::Updates::UpdateShortSentMessage(sent) => {
            return Some(Acknowledgement {
                id: sent.id,
                date: Some(sent.date),
            });
        }
        tl::enums::Updates::UpdateShort(short) => (vec![short.update], short.date),
        tl::enums::Updates::Updates(batch) => (batch.updates, batch.date),
        tl::enums::Updates::Combined(batch) => (batch.updates, batch.date),
        _ => return None,
    };
    updates.into_iter().find_map(|update| match update {
        tl::enums::Update::MessageId(id) if id.random_id == nonce => Some(Acknowledgement {
            id: id.id,
            date: (date > 0).then_some(date),
        }),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::{acknowledgement, tl, Acknowledgement};

    #[test]
    fn batch_acknowledges_only_the_exact_nonce() {
        let batch = || {
            tl::types::Updates {
                updates: vec![tl::types::UpdateMessageId {
                    id: 500,
                    random_id: 75,
                }
                .into()],
                users: vec![],
                chats: vec![],
                date: 123,
                seq: 0,
            }
            .into()
        };
        assert_eq!(
            acknowledgement(batch(), 75),
            Some(Acknowledgement {
                id: 500,
                date: Some(123)
            })
        );
        assert_eq!(acknowledgement(batch(), 76), None);
    }
}
