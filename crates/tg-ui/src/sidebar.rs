//! Dialog list with the seven sidebar deltas from the phase A spec.
//!
//! D1 coloured group sender, D2 media preview labels, D3 pin glyph, D4 muted
//! badge colours, D5 archived aggregate row, D6 rail badge (see `rail.rs`),
//! D7 centred empty-state pill (see `shell.rs`).

use chrono::Offset;
use iced::widget::{button, column, container, row, scrollable, svg, text, text_input, Column};
use iced::{Element, Fill};
use tg_app::layout_config::LayoutConfig;
use tg_app::model::Preview;
use tg_app::state::State;
use tg_app::UserAction;

use crate::icons;
use crate::message::{ContextTarget, Message};
use crate::theme::{rgb, ThemeTokens};

/// Render the sidebar from state and configured width.
pub fn view<'a>(state: &'a State, config: &'a LayoutConfig) -> Element<'a, Message> {
    let tokens = ThemeTokens::default();
    let search = text_input("Search", &state.query)
        .on_input(Message::SearchInput)
        .padding(8)
        .width(Fill);
    let mut list = Column::new().spacing(0);

    if state.active_folder == 1 {
        list = list.push(archived_row(state, &tokens));
    }
    for chat in state.visible_chats() {
        let badge = if chat.muted {
            tokens.muted
        } else {
            tokens.unread_badge
        };
        let time = dialog_time(chat.date);
        let name = text(chat.title).size(14).color(tokens.text).width(Fill);
        let mut head = row![name, text(time).size(11).color(tokens.muted)];
        if chat.pinned {
            head = head.push(svg(icons::handle("map-pin")).width(12).height(12));
        }
        let preview = preview_row(&chat.preview, &tokens);
        let mut body = column![head, preview].spacing(3);
        if !chat.draft.is_empty() {
            body = body.push(
                text(format!("Draft: {}", chat.draft))
                    .size(12)
                    .color(tokens.danger),
            );
        }
        let avatar = container(text(chat.initials.clone()).size(16).color(tokens.text))
            .width(48)
            .height(48)
            .center_x(Fill)
            .center_y(Fill)
            .style(ThemeTokens::panel(rgb(chat.color)));
        let mut content = row![avatar, body].spacing(10).padding([8, 10]);
        if chat.unread > 0 {
            content = content.push(
                container(
                    text(if chat.unread > 9 {
                        "9+".into()
                    } else {
                        chat.unread.to_string()
                    })
                    .size(11)
                    .color(tokens.text),
                )
                .style(ThemeTokens::panel(badge))
                .padding(4)
                .center_y(Fill),
            );
        }
        list = list.push(
            button(content)
                .width(Fill)
                .style(ThemeTokens::flat_button(tokens.sidebar_bg, tokens.text))
                .on_press(Message::Action(UserAction::SelectChat(chat.id))),
        );
    }

    container(column![search, scrollable(list).height(Fill)].spacing(6))
        .width(u32::from(config.clamp_sidebar(config.sidebar_width)))
        .height(Fill)
        .padding(6)
        .style(ThemeTokens::panel(tokens.sidebar_bg))
        .into()
}

fn preview_row(preview: &Preview, tokens: &ThemeTokens) -> iced::Element<'static, Message> {
    match preview {
        Preview::Sender {
            name,
            color,
            text: body,
        } => row![
            text(format!("{name}:")).size(13).color(rgb(*color)),
            text(body.clone()).size(13).color(tokens.muted),
        ]
        .spacing(2)
        .into(),
        Preview::Media { kind, caption } => row![
            svg(icons::handle("file-image")).width(14).height(14),
            text(if caption.is_empty() {
                kind.label().to_owned()
            } else {
                format!("{}: {caption}", kind.label())
            })
            .size(13)
            .color(tokens.link),
        ]
        .spacing(4)
        .into(),
        Preview::Draft(body) => text(format!("Draft: {body}"))
            .size(13)
            .color(tokens.danger)
            .into(),
        other => text(other.label()).size(13).color(tokens.muted).into(),
    }
}

fn archived_row<'a>(state: &'a State, tokens: &ThemeTokens) -> iced::Element<'a, Message> {
    let count = state.chats.iter().filter(|chat| chat.archived).count();
    let caption = format!("...and {count} more chats");
    let body = column![
        text("Archived").size(14).color(tokens.text),
        text(caption).size(12).color(tokens.muted),
    ]
    .spacing(2);
    button(
        row![svg(icons::handle("archive")).width(22).height(22), body]
            .spacing(10)
            .padding(8),
    )
    .width(Fill)
    .style(ThemeTokens::flat_button(tokens.sidebar_bg, tokens.text))
    .on_press(Message::OpenMenu(ContextTarget::Chat(1)))
    .into()
}

fn dialog_time(timestamp: i64) -> String {
    let offset = chrono::Local::now().offset().fix().local_minus_utc();
    layout_core::format_dialog_date_at(timestamp, chrono::Utc::now().timestamp(), offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_time_uses_local_clock() {
        let label = dialog_time(chrono::Utc::now().timestamp());
        assert_eq!(label.len(), 5);
        assert!(label.contains(':'));
    }
}
