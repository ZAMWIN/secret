//! Dialog list with tdesktop row metrics and the sidebar deltas D1–D7.
//!
//! Rows are 68 px with a 48 px letter avatar; names and previews are forced to
//! one line with an ellipsis. Groups colour the sender prefix, media gets an
//! icon plus coloured caption, unread badges follow mute state and pinned chats
//! show a pin glyph instead of an emoji.

use chrono::Offset;
use iced::widget::{button, container, row, scrollable, svg, text, text_input, Column};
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
        list = list.push(dialog_row(&chat, &tokens));
    }

    container(
        Column::new()
            .push(search)
            .push(
                scrollable(list)
                    .height(Fill)
                    .style(ThemeTokens::themed_scrollbar),
            )
            .spacing(6),
    )
    .width(u32::from(config.clamp_sidebar(config.sidebar_width)))
    .height(Fill)
    .padding(6)
    .style(ThemeTokens::panel(tokens.sidebar_bg))
    .into()
}

fn semibold() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..iced::Font::default()
    }
}

/// Cut a label to one line; tdesktop ellipsises rather than wrapping.
pub fn ellipsis(value: &str, max_chars: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= max_chars {
        return value.to_owned();
    }
    if max_chars == 0 {
        return String::new();
    }
    let mut out: String = chars[..max_chars - 1].iter().collect();
    out.push('…');
    out
}

fn dialog_row(chat: &tg_app::model::Chat, tokens: &ThemeTokens) -> Element<'static, Message> {
    let badge = if chat.muted {
        tokens.muted
    } else {
        tokens.unread_badge
    };
    let name = text(ellipsis(&chat.title, 22))
        .font(semibold())
        .size(14)
        .color(tokens.text)
        .width(Fill);
    let mut head = row![
        name,
        text(dialog_time(chat.date)).size(12).color(tokens.muted)
    ];
    if chat.pinned {
        head = head.push(svg(icons::handle("map-pin")).width(12).height(12));
    }
    let mut body = Column::new()
        .spacing(3)
        .push(head)
        .push(preview_row(&chat.preview, tokens));
    if !chat.draft.is_empty() {
        body = body.push(
            text(ellipsis(&format!("Draft: {}", chat.draft), 34))
                .size(12)
                .color(tokens.danger),
        );
    }
    let avatar = container(text(chat.initials.clone()).size(18).color(tokens.text))
        .width(48)
        .height(48)
        .center_x(Fill)
        .center_y(Fill)
        .style(ThemeTokens::panel(rgb(chat.color)));
    let mut content = row![avatar, body].spacing(10).padding([8, 8]);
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
    button(container(content).height(68))
        .width(Fill)
        .style(ThemeTokens::flat_button(tokens.sidebar_bg, tokens.text))
        .on_press(Message::Action(UserAction::SelectChat(chat.id)))
        .into()
}

fn preview_row(preview: &Preview, tokens: &ThemeTokens) -> Element<'static, Message> {
    match preview {
        Preview::Sender {
            name,
            color,
            text: body,
        } => row![
            text(format!("{}:", ellipsis(name, 12)))
                .size(13)
                .color(rgb(*color)),
            text(ellipsis(body, 26)).size(13).color(tokens.muted),
        ]
        .spacing(2)
        .into(),
        Preview::Media { kind, caption } => {
            let label = if caption.is_empty() {
                kind.label().to_owned()
            } else {
                format!("{}: {caption}", kind.label())
            };
            row![
                svg(icons::handle("file-image")).width(14).height(14),
                text(ellipsis(&label, 32)).size(13).color(tokens.link),
            ]
        }
        .spacing(4)
        .into(),
        Preview::Draft(body) => text(ellipsis(&format!("Draft: {body}"), 32))
            .size(13)
            .color(tokens.danger)
            .into(),
        other => text(ellipsis(&other.label(), 32))
            .size(13)
            .color(tokens.muted)
            .into(),
    }
}

fn archived_row(state: &State, tokens: &ThemeTokens) -> Element<'static, Message> {
    let count = state.chats.iter().filter(|chat| chat.archived).count();
    let avatar = container(svg(icons::handle("archive-fill")).width(26).height(26))
        .width(48)
        .height(48)
        .center_x(Fill)
        .center_y(Fill)
        .style(ThemeTokens::panel(tokens.accent));
    let body = Column::new()
        .spacing(3)
        .push(
            text("Archived")
                .font(semibold())
                .size(14)
                .color(tokens.text),
        )
        .push(
            text(ellipsis(&format!("...and {count} more chats"), 32))
                .size(13)
                .color(tokens.muted),
        );
    button(container(row![avatar, body].spacing(10).padding([8, 8])).height(68))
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
    fn dialog_time_for_recent_is_a_clock_not_epoch() {
        let now = chrono::Utc::now().timestamp();
        let label = dialog_time(now - 3_600);
        assert!(!label.contains("01.01.70"), "got {label}");
        assert!(label.contains(':'));
    }

    #[test]
    fn ellipsis_keeps_one_line() {
        let label = ellipsis("Saved Messages", 8);
        assert!(!label.contains('\n'));
        assert!(label.ends_with('…'));
    }
}
