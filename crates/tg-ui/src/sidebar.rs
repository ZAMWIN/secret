//! Dialog list with tdesktop row metrics and the sidebar deltas D1–D7.
//!
//! Rows are 62 px with a 46 px letter avatar; names and previews are forced to
//! one line with an ellipsis. Groups colour the sender prefix, media gets an
//! icon plus coloured caption, unread badges follow mute state and pinned chats
//! show a pin glyph instead of an emoji.

use std::ops::Range;

use chrono::Offset;
use iced::widget::text::Wrapping;
use iced::widget::{
    button, container, image, row, scrollable, stack, svg, text, text_input, Column, Space,
};
use iced::{ContentFit, Element, Fill};
use tg_app::layout_config::LayoutConfig;
use tg_app::model::{AvatarTarget, Chat, ChatKind, Preview};
use tg_app::state::State;
use tg_app::UserAction;

use crate::icons;
use crate::message::Message;
use crate::theme::{rgb, ThemeTokens};

pub(crate) const SCROLL_ID: &str = "dialog-list";
const ROW_HEIGHT: f32 = layout_core::DIALOG_ROW_HEIGHT as f32;
const OVERSCAN: usize = 4;
const ROW_PADDING_H: u16 = 10;
const ROW_PADDING_V: u16 = 8;
const AVATAR_WIDTH: u32 = 46;
const CONTENT_GAP: u32 = 12;
const PIN_WIDTH: u32 = 12;
const MEDIA_ICON_WIDTH: u32 = 14;
const MEDIA_ICON_GAP: u32 = 4;
const SENDER_PREFIX_MAX_WIDTH: u32 = 84;

/// Render the sidebar from state and configured width.
pub fn view<'a>(
    state: &'a State,
    config: &'a LayoutConfig,
    offset: f32,
    viewport: f32,
) -> Element<'a, Message> {
    let tokens = ThemeTokens::default();
    // Search is an inset pill (owner 7.5.3 night screenshots): muted
    // fill, fully rounded ends, transparent input inside. The
    // main-menu button lives at the rail's top, not beside search.
    let search = container(
        text_input("Search", &state.query)
            .size(14)
            .on_input(Message::SearchInput)
            .padding([4, 6])
            .width(Fill)
            .style(ThemeTokens::search_input(tokens.muted, tokens.accent)),
    )
    .width(Fill)
    .padding([2, 10])
    .style(move |_theme| container::Style {
        background: Some(tokens.search_bg.into()),
        border: iced::Border {
            radius: 999.0.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    });
    let archived = usize::from(state.active_folder == 1);
    let visible = state.visible_chat_rows().count();
    let count = archived + visible;
    let window = row_window(count, offset, viewport);
    let sidebar_width = u32::from(config.clamp_sidebar(config.sidebar_width));
    let mut list = Column::new().width(Fill);
    list = list.push(Space::new().height(window.start as f32 * ROW_HEIGHT));
    if archived != 0 && window.contains(&0) {
        list = list.push(archived_row(state, &tokens, sidebar_width));
    }
    let now = chrono::Local::now();
    let utc_offset = now.offset().fix().local_minus_utc();
    let start = window.start.saturating_sub(archived).min(visible);
    let end = window.end.saturating_sub(archived).min(visible);
    for chat in state
        .visible_chat_rows()
        .skip(start)
        .take(end.saturating_sub(start))
    {
        let date = layout_core::format_dialog_date_at(chat.date, now.timestamp(), utc_offset);
        list = list.push(dialog_row(
            chat,
            date,
            &tokens,
            sidebar_width,
            state.settings.show_unread_count,
            state.selected == Some(chat.id),
        ));
    }
    list = list.push(Space::new().height((count - window.end) as f32 * ROW_HEIGHT));

    container(
        Column::new()
            .push(
                container(search)
                    .padding([0, 12])
                    .center_y(u32::from(config.header_height)),
            )
            .push(
                scrollable(list)
                    .id(SCROLL_ID)
                    .width(Fill)
                    .height(Fill)
                    .on_scroll(|viewport| Message::SidebarScrolled {
                        offset: viewport.absolute_offset().y,
                        height: viewport.bounds().height,
                    })
                    .style(ThemeTokens::themed_scrollbar),
            ),
    )
    .width(u32::from(config.clamp_sidebar(config.sidebar_width)))
    .height(Fill)
    .style(ThemeTokens::panel(tokens.sidebar_bg))
    .into()
}

fn row_window(count: usize, offset: f32, viewport: f32) -> Range<usize> {
    let max_offset = (count as f32).mul_add(ROW_HEIGHT, -viewport).max(0.0);
    let offset = offset.clamp(0.0, max_offset);
    let start = (offset / ROW_HEIGHT) as usize;
    let end = ((offset + viewport) / ROW_HEIGHT).ceil() as usize;
    start.saturating_sub(OVERSCAN)..end.saturating_add(OVERSCAN).min(count)
}

pub(crate) fn visible_avatar_requests(
    state: &State,
    offset: f32,
    viewport: f32,
) -> Vec<AvatarTarget> {
    let chats: Vec<_> = state.visible_chat_rows().collect();
    let archived = usize::from(state.active_folder == 1);
    let window = row_window(archived + chats.len(), offset, viewport);
    let start = window.start.saturating_sub(archived).min(chats.len());
    let end = window.end.saturating_sub(archived).min(chats.len());
    chats[start..end]
        .iter()
        .filter(|chat| chat.kind != ChatKind::Saved && chat.avatar.is_none())
        .map(|chat| AvatarTarget::Chat(chat.id))
        .take(32)
        .collect()
}

/// Sidebar preview tick for an outgoing last message (double when
/// the peer has read it, single when only delivered).
const fn preview_tick(outgoing: bool, read: bool) -> Option<&'static str> {
    if !outgoing {
        None
    } else if read {
        Some("✓✓")
    } else {
        Some("✓")
    }
}

fn semibold() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..iced::Font::default()
    }
}

/// Cut a label to an approximate character budget for legacy callers.
#[must_use]
pub fn ellipsis(value: &str, max_chars: usize) -> String {
    let max_width = u32::try_from(max_chars)
        .unwrap_or(u32::MAX)
        .saturating_mul(7);
    ellipsis_width(value, max_width, 14)
}

fn ellipsis_width(value: &str, max_width: u32, font_size: u16) -> String {
    layout_core::truncate_with_ellipsis(value, max_width, |text| measure_text(text, font_size))
}

fn measure_text(value: &str, font_size: u16) -> u32 {
    layout_core::text_width(value, font_size)
}

/// Overlay a small presence dot at the avatar's bottom-right corner.
fn with_online_dot(
    avatar: Element<'static, Message>,
    online: bool,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    if !online {
        return avatar;
    }
    let dot = container(Space::new())
        .center(10)
        .style(ThemeTokens::avatar(tokens.online));
    let layer = container(dot)
        .width(Fill)
        .height(Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .align_y(iced::alignment::Vertical::Bottom);
    stack![avatar, layer].into()
}

fn row_body_width(sidebar_width: u32) -> u32 {
    let fixed = u32::from(ROW_PADDING_H) * 2 + AVATAR_WIDTH + CONTENT_GAP;
    sidebar_width.saturating_sub(fixed)
}

fn dialog_row(
    chat: &Chat,
    date: String,
    tokens: &ThemeTokens,
    sidebar_width: u32,
    show_unread: bool,
    selected: bool,
) -> Element<'static, Message> {
    let has_unread = show_unread && (chat.unread > 0 || chat.unread_mark);
    let body_width = row_body_width(sidebar_width);
    let date_width = measure_text(&date, 13);
    // Right-side decorations in the head line (tdesktop dialogs):
    // verified badge after the name, preview ticks before the date,
    // bot glyph before the name.
    let ticks = preview_tick(chat.preview_outgoing, chat.preview_read);
    // layout_core's width estimate prices '✓' at ~0, which overlapped
    // the date in owner screenshots — fixed metrics at 13px instead.
    let ticks_width = match ticks {
        Some("✓✓") => 16,
        Some(_) => 8,
        None => 0,
    };
    let verified_width = if chat.verified { 18 } else { 0 };
    let bot_width = if chat.is_bot { 18 } else { 0 };
    let gaps =
        4 * (1 + u32::from(chat.verified) + u32::from(chat.is_bot) + u32::from(ticks.is_some()));
    let name_width = body_width
        .saturating_sub(date_width)
        .saturating_sub(ticks_width)
        .saturating_sub(verified_width)
        .saturating_sub(bot_width)
        .saturating_sub(gaps);
    let badge = if selected {
        iced::Color::WHITE
    } else if chat.muted {
        tokens.muted
    } else {
        tokens.unread_badge
    };
    // On the selected (accent-blue) row tdesktop lightens date and
    // preview instead of the usual muted grey (owner-6 screenshot).
    let subdued = if selected {
        iced::Color {
            a: 0.78,
            ..iced::Color::WHITE
        }
    } else {
        tokens.muted
    };
    let name = text(ellipsis_width(&chat.title, name_width, 15))
        .font(semibold())
        .size(15)
        .color(if selected {
            iced::Color::WHITE
        } else {
            tokens.text
        })
        .width(name_width)
        .wrapping(Wrapping::None);
    let mut head = row![].spacing(4).width(body_width);
    if chat.is_bot {
        if let Some(icon) = crate::icons::td_icon("dialogs_dialogs_bot__muted", 14) {
            head = head.push(icon);
        }
    }
    head = head.push(name);
    if chat.verified {
        head = head.push(
            container(text("✓").size(9).color(tokens.text))
                .center(14)
                .style(ThemeTokens::avatar(tokens.link)),
        );
    }
    if let Some(mark) = ticks {
        head = head.push(
            text(mark)
                .size(13)
                .color(if selected {
                    subdued
                } else if chat.preview_read {
                    tokens.link
                } else {
                    tokens.muted
                })
                .width(ticks_width)
                .wrapping(Wrapping::None),
        );
    }
    let head = head.push(
        text(date)
            .size(13)
            .color(subdued)
            .width(date_width)
            .wrapping(Wrapping::None),
    );
    // tdesktop paints the pin at the end of the preview line, not by the name.
    let reserved = if has_unread {
        22 + 8 * u32::try_from(chat.unread.to_string().len()).unwrap_or(10)
    } else if chat.pinned {
        PIN_WIDTH
    } else {
        0
    };
    let preview_width = body_width.saturating_sub(reserved);
    let preview = if chat.draft.is_empty() {
        preview_row(&chat.preview, preview_width, tokens, subdued)
    } else {
        preview_row(
            &Preview::Draft(chat.draft.clone()),
            preview_width,
            tokens,
            subdued,
        )
    };
    let preview: Element<'static, Message> = if has_unread {
        let count = if chat.unread > 0 {
            chat.unread.to_string()
        } else {
            String::new()
        };
        let pill = container(text(count).font(semibold()).size(12).color(if selected {
            tokens.dialog_active
        } else {
            iced::Color::WHITE
        }))
        .padding([2, 6])
        .style(ThemeTokens::badge(badge));
        row![
            container(preview).width(preview_width),
            container(pill).align_right(Fill)
        ]
        .align_y(iced::Center)
        .width(body_width)
        .into()
    } else if chat.pinned {
        row![preview, icons::td_icon("dialogs_dialogs_pinned__muted", 12)]
            .width(body_width)
            .into()
    } else {
        preview
    };
    let body = Column::new()
        .width(body_width)
        .spacing(3)
        .push(head)
        .push(preview);
    let content = row![dialog_avatar(chat, tokens), body]
        .spacing(CONTENT_GAP)
        .padding([ROW_PADDING_V, ROW_PADDING_H])
        .align_y(iced::alignment::Vertical::Center);
    let dialog = button(container(content).height(Fill))
        .width(Fill)
        .height(ROW_HEIGHT)
        .padding(0)
        .clip(true)
        .style(tokens.list_row(
            if selected {
                tokens.dialog_active
            } else {
                tokens.sidebar_bg
            },
            selected,
        ))
        .on_press(Message::Action(UserAction::SelectChat(chat.id)));
    iced::widget::mouse_area(dialog)
        .on_right_press(Message::OpenMenu(crate::message::ContextTarget::Chat(
            chat.id,
        )))
        .into()
}

fn dialog_avatar(chat: &Chat, tokens: &ThemeTokens) -> Element<'static, Message> {
    if chat.kind == ChatKind::Saved {
        return container(icons::td_icon("menu_saved_messages__light", 26))
            .center(AVATAR_WIDTH)
            .style(ThemeTokens::avatar(tokens.accent))
            .into();
    }
    let avatar = if let Some(avatar) = &chat.avatar {
        image(crate::avatar::handle(avatar))
            .width(AVATAR_WIDTH)
            .height(AVATAR_WIDTH)
            .content_fit(ContentFit::Cover)
            .border_radius(AVATAR_WIDTH as f32 / 2.0)
            .into()
    } else {
        container(text(chat.initials.clone()).size(18).color(tokens.text))
            .center(AVATAR_WIDTH)
            .style(ThemeTokens::avatar(rgb(chat.color)))
            .into()
    };
    with_online_dot(avatar, chat.online, tokens)
}

fn preview_row(
    preview: &Preview,
    width: u32,
    tokens: &ThemeTokens,
    body_color: iced::Color,
) -> Element<'static, Message> {
    match preview {
        Preview::Sender {
            name,
            color,
            text: body,
        } => {
            let sender_width = measure_text(&format!("{name}:"), 14)
                .min(SENDER_PREFIX_MAX_WIDTH)
                .min(width);
            let body_width = width.saturating_sub(sender_width).saturating_sub(2);
            row![
                text(ellipsis_width(&format!("{name}:"), sender_width, 14))
                    .size(14)
                    .color(rgb(*color))
                    .width(sender_width)
                    .wrapping(Wrapping::None),
                text(ellipsis_width(body, body_width, 14))
                    .size(14)
                    .color(body_color)
                    .width(body_width)
                    .wrapping(Wrapping::None),
            ]
            .width(width)
            .spacing(2)
            .into()
        }
        Preview::Media { kind, caption } => {
            let label = if caption.is_empty() {
                kind.label().to_owned()
            } else {
                format!("{}: {caption}", kind.label())
            };
            let label_width = width.saturating_sub(MEDIA_ICON_WIDTH + MEDIA_ICON_GAP);
            row![
                svg(icons::handle("file-image"))
                    .width(MEDIA_ICON_WIDTH)
                    .height(MEDIA_ICON_WIDTH),
                text(ellipsis_width(&label, label_width, 14))
                    .size(14)
                    .color(tokens.link)
                    .width(label_width)
                    .wrapping(Wrapping::None),
            ]
            .width(width)
        }
        .spacing(4)
        .into(),
        Preview::Draft(body) => text(ellipsis_width(&format!("Draft: {body}"), width, 14))
            .size(14)
            .color(tokens.danger)
            .width(Fill)
            .wrapping(Wrapping::None)
            .into(),
        other => text(ellipsis_width(&other.label(), width, 14))
            .size(14)
            .color(body_color)
            .width(Fill)
            .wrapping(Wrapping::None)
            .into(),
    }
}

fn archived_row(
    state: &State,
    tokens: &ThemeTokens,
    sidebar_width: u32,
) -> Element<'static, Message> {
    let count = state.chats.iter().filter(|chat| chat.archived).count();
    let body_width = row_body_width(sidebar_width);
    let avatar = container(svg(icons::handle("archive-fill")).width(26).height(26))
        .center(AVATAR_WIDTH)
        .style(ThemeTokens::avatar(tokens.accent));
    let body = Column::new()
        .width(body_width)
        .spacing(3)
        .push(
            text("Archived")
                .font(semibold())
                .size(14)
                .color(tokens.text)
                .width(Fill)
                .wrapping(Wrapping::None),
        )
        .push(
            text(ellipsis_width(
                &format!("...and {count} more chats"),
                body_width,
                13,
            ))
            .size(13)
            .color(tokens.muted)
            .width(Fill)
            .wrapping(Wrapping::None),
        );
    button(
        container(
            row![avatar, body]
                .spacing(CONTENT_GAP)
                .padding([ROW_PADDING_V, ROW_PADDING_H]),
        )
        .height(Fill),
    )
    .width(Fill)
    .height(ROW_HEIGHT)
    .padding(0)
    .clip(true)
    .style(ThemeTokens::flat_button(
        if state.active_folder == 1 {
            tokens.dialog_active
        } else {
            tokens.sidebar_bg
        },
        tokens.text,
    ))
    .on_press(archived_action())
    .into()
}

/// Pressing the archived row switches the dialog list to the archived folder.
const fn archived_action() -> Message {
    Message::Action(UserAction::SelectFolder(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64) -> Chat {
        Chat {
            id,
            title: format!("Chat {id}"),
            kind: ChatKind::Private,
            private_user_id: None,
            is_contact: false,
            is_bot: false,
            initials: "C".into(),
            color: 0,
            avatar: None,
            preview: Preview::Empty,
            preview_outgoing: false,
            preview_read: false,
            verified: false,
            date: id,
            unread: 0,
            pinned: false,
            order: 0,
            muted: false,
            archived: false,
            unread_mark: false,
            online: false,
            draft: String::new(),
            folders: vec![0],
            server_folders: Vec::new(),
            has_photo: true,
        }
    }

    #[test]
    fn archived_row_opens_the_archived_folder() {
        let Message::Action(UserAction::SelectFolder(folder)) = archived_action() else {
            panic!("the archived row must select a folder, not open a chat menu");
        };
        let mut state = State::new();
        state.apply(tg_app::Delta::ActiveFolder(folder));
        assert_eq!(state.active_folder, 1);
    }

    #[test]
    fn saved_bookmark_skips_the_online_overlay_and_photo_request() {
        let tokens = ThemeTokens::default();
        let mut saved = chat(7);
        saved.kind = ChatKind::Saved;
        saved.online = true;
        let mut peer = chat(8);
        peer.online = true;

        assert!(icons::td_handle("menu_saved_messages__light").is_some());
        let layers = |chat| dialog_avatar(chat, &tokens).as_widget().children().len();
        assert!(layers(&saved) < layers(&peer));

        let mut state = State::new();
        state.apply(tg_app::Delta::Chats(vec![saved, peer]));
        assert_eq!(
            visible_avatar_requests(&state, 0.0, 136.0),
            [AvatarTarget::Chat(8)]
        );
    }

    #[test]
    fn avatar_requests_follow_the_visible_sidebar_window() {
        let mut state = State::new();
        state.apply(tg_app::Delta::Chats((0..40).map(chat).collect()));

        let top = visible_avatar_requests(&state, 0.0, 136.0);
        let bottom = visible_avatar_requests(&state, 40.0 * ROW_HEIGHT, 136.0);

        assert!(top.contains(&AvatarTarget::Chat(39)));
        assert!(!top.contains(&AvatarTarget::Chat(0)));
        assert!(bottom.contains(&AvatarTarget::Chat(0)));
        assert!(!bottom.contains(&AvatarTarget::Chat(39)));
    }

    #[test]
    fn a_thousand_dialogs_keep_constant_scroll_height_and_reach_the_last_row() {
        let count = 1_000;
        let viewport = 600.0;
        for offset in [0.0, 31_234.0, (count as f32).mul_add(ROW_HEIGHT, -viewport)] {
            let window = row_window(count, offset, viewport);
            assert!(window.len() <= 20, "built {} rows", window.len());
            assert_eq!(
                (window.start + window.len() + count - window.end) as f32 * ROW_HEIGHT,
                count as f32 * ROW_HEIGHT
            );
        }
        assert_eq!(row_window(count, 67_400.0, viewport).end, count);
    }

    #[test]
    fn shrinking_the_list_keeps_rows_visible_at_a_stale_scroll_offset() {
        assert_eq!(row_window(2, 67_400.0, 600.0), 0..2);
        assert_eq!(row_window(0, 67_400.0, 600.0), 0..0);
    }

    #[test]
    fn dialog_time_for_recent_is_a_clock_not_epoch() {
        let now = chrono::Local::now();
        let label = layout_core::format_dialog_date_at(
            now.timestamp() - 3_600,
            now.timestamp(),
            now.offset().fix().local_minus_utc(),
        );
        assert!(!label.contains("01.01.70"), "got {label}");
        assert!(label.contains(':'));
    }

    #[test]
    fn preview_ticks_follow_outgoing_and_read_state() {
        assert_eq!(preview_tick(false, true), None);
        assert_eq!(preview_tick(true, false), Some("✓"));
        assert_eq!(preview_tick(true, true), Some("✓✓"));
    }

    #[test]
    fn dialog_row_builds_selected_unread_and_muted() {
        // Owner 7.5.3 screenshots: the selected chat paints the accent
        // row; unread chats paint the pill badge; muted chats grey it.
        let tokens = ThemeTokens::default();
        let mut selected_unread = chat(7);
        selected_unread.unread = 12;
        let _ = dialog_row(&selected_unread, "21:00".into(), &tokens, 320, true, true);
        let mut muted = chat(8);
        muted.muted = true;
        muted.unread = 3;
        let _ = dialog_row(&muted, "21:00".into(), &tokens, 320, true, false);
        let _ = dialog_row(&chat(9), "21:00".into(), &tokens, 320, true, false);
    }

    #[test]
    fn ellipsis_keeps_one_line() {
        let label = ellipsis("Saved Messages", 8);
        assert!(!label.contains('\n'));
        assert!(label.ends_with('…'));
    }

    #[test]
    fn sidebar_ellipsis_stays_within_unicode_width_budgets() {
        let family = "👨‍👩‍👧‍👦";
        let samples = [
            "x".repeat(40),
            "漢字かなカナ漢字".to_owned(),
            "العربيةالعربية".to_owned(),
            format!("{family}{family}"),
        ];
        for sample in samples {
            let label = ellipsis_width(&sample, 80, 14);
            assert!(label.ends_with('…'), "label was not truncated: {label:?}");
            assert!(
                !label.contains('\n'),
                "label contains a line break: {label:?}"
            );
            assert!(
                measure_text(&label, 14) <= 80,
                "label exceeds the budget: {label:?}"
            );
        }
        assert!(ellipsis_width(&format!("{family}{family}"), 80, 14).starts_with(family));
    }
}
