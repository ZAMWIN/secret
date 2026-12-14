//! Message-row actions displayed beside the message they target.

use iced::widget::{button, container, row, text, Space};
use iced::{Element, Fill};
use tg_app::model::{Message, SendState};

use crate::message::{ContextTarget, Message as UiMessage};
use crate::theme::ThemeTokens;

pub fn matches(target: Option<ContextTarget>, message: &Message) -> bool {
    target
        == Some(ContextTarget::Message {
            chat: message.chat_id,
            id: message.id,
        })
}

pub fn view(
    message: &Message,
    tokens: &ThemeTokens,
    confirm_delete: bool,
    incoming_gutter: f32,
    pinned: bool,
) -> Element<'static, UiMessage> {
    let panel_style = ThemeTokens::panel(tokens.header_bg);
    let menu: Element<'static, UiMessage> = if confirm_delete {
        let actions = row![
            text("Delete this message for everyone?")
                .size(12)
                .color(tokens.text),
            action_button(
                "Delete",
                UiMessage::Action(tg_app::UserAction::Delete {
                    chat: message.chat_id,
                    id: message.id,
                    revoke: true,
                }),
                tokens,
            ),
            action_button("Cancel", UiMessage::CloseMenu, tokens),
        ]
        .spacing(4)
        .wrap();
        container(actions)
            .width(iced::Length::Shrink)
            .padding(4)
            .style(panel_style)
            .into()
    } else {
        let mut actions = vec![
            action_button(
                "Reply",
                UiMessage::Action(tg_app::UserAction::Reply {
                    chat: message.chat_id,
                    id: message.id,
                }),
                tokens,
            ),
            action_button("Copy", UiMessage::Copy(message.text.clone()), tokens),
        ];
        if message.id > 0 {
            actions.push(action_button(
                "👍",
                UiMessage::Action(tg_app::UserAction::React {
                    chat: message.chat_id,
                    id: message.id,
                    emoji: "👍".into(),
                }),
                tokens,
            ));
            actions.push(action_button(
                "React",
                UiMessage::OpenReactionPicker {
                    chat: message.chat_id,
                    id: message.id,
                },
                tokens,
            ));
            actions.push(action_button(
                "Select text",
                UiMessage::OpenTextSelection {
                    chat: message.chat_id,
                    id: message.id,
                    text: message.text.clone(),
                },
                tokens,
            ));
            actions.push(action_button(
                "Forward",
                UiMessage::StartForward {
                    chat: message.chat_id,
                    id: message.id,
                },
                tokens,
            ));
            if message.can_edit_text() {
                actions.push(action_button(
                    "Edit",
                    UiMessage::Action(tg_app::UserAction::BeginEdit {
                        chat: message.chat_id,
                        id: message.id,
                    }),
                    tokens,
                ));
            }
            actions.push(action_button(
                if pinned { "Unpin" } else { "Pin" },
                UiMessage::Action(if pinned {
                    tg_app::UserAction::UnpinMessage {
                        chat: message.chat_id,
                        id: message.id,
                    }
                } else {
                    tg_app::UserAction::PinMessage {
                        chat: message.chat_id,
                        id: message.id,
                    }
                }),
                tokens,
            ));
            actions.push(action_button(
                "Delete",
                UiMessage::ConfirmDelete {
                    chat: message.chat_id,
                    id: message.id,
                },
                tokens,
            ));
        } else if message.state == SendState::Failed {
            actions.push(action_button(
                "Retry send",
                UiMessage::Action(tg_app::UserAction::Retry {
                    chat: message.chat_id,
                    id: message.id,
                }),
                tokens,
            ));
            actions.push(action_button(
                "Dismiss",
                UiMessage::Action(tg_app::UserAction::DismissFailed {
                    chat: message.chat_id,
                    id: message.id,
                }),
                tokens,
            ));
        }
        actions.push(action_button("Close", UiMessage::CloseMenu, tokens));
        container(row(actions).spacing(4).wrap())
            .width(iced::Length::Shrink)
            .padding(4)
            .style(panel_style)
            .into()
    };

    let leading = if message.outgoing {
        Space::new().width(Fill)
    } else {
        Space::new().width(iced::Length::Fixed(incoming_gutter))
    };
    row![leading, menu].width(Fill).into()
}

fn action_button(
    label: &'static str,
    message: UiMessage,
    tokens: &ThemeTokens,
) -> Element<'static, UiMessage> {
    button(text(label).size(12).color(tokens.text))
        .padding([4, 8])
        .on_press(message)
        .style(ThemeTokens::flat_button(tokens.header_bg, tokens.text))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_target_matches_both_chat_and_message_ids() {
        let message = Message {
            id: 7,
            chat_id: 9,
            sender_id: 3,
            sender_name: "Alex".into(),
            sender_color: 0x52_88_c1,
            text: "hello".into(),
            rich_text: None,
            detail: None,
            date: 1,
            outgoing: false,
            state: SendState::Sent,
            reply: None,
            media: None,
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            reactions: Vec::new(),
            random_id: 0,
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
        };
        assert!(matches(
            Some(ContextTarget::Message { chat: 9, id: 7 }),
            &message
        ));
        assert!(!matches(
            Some(ContextTarget::Message { chat: 8, id: 7 }),
            &message
        ));
        assert!(!matches(Some(ContextTarget::Chat(9)), &message));
    }
}
