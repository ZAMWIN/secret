//! Auto-growing composer with tdesktop controls and an anchored emoji panel.
//!
//! The emoji button toggles a panel just above the composer; Esc or a second
//! click closes it. Enter sends while `send_by_enter` is on; the send button
//! always sends, so Enter can be reserved for the field. Reply and edit
//! banners carry the target name and a snippet.

use iced::widget::{button, container, image, row, scrollable, svg, text, text_input, Column};
use iced::{Element, Length};
use tg_app::emoji::{self, Category};
use tg_app::state::State;
use tg_app::UserAction;

use crate::icons;
use crate::message::Message;
use crate::theme::ThemeTokens;

/// Which section of the anchored panel is showing (tdesktop tabs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmojiTab {
    /// Built-in emoji categories.
    #[default]
    Emoji,
    /// Sendable stickers from the catalogue.
    Stickers,
    /// GIF search (not backed by a client call yet).
    Gifs,
}

impl EmojiTab {
    /// Tab caption in panel order.
    pub const ALL: [Self; 3] = [Self::Emoji, Self::Stickers, Self::Gifs];

    /// Short tab label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Emoji => "Emoji",
            Self::Stickers => "Stickers",
            Self::Gifs => "GIFs",
        }
    }
}

/// Composer input id (profile Message button focuses it).
#[must_use]
pub const fn input_id() -> iced::widget::Id {
    iced::widget::Id::new("composer-input")
}

/// Render the composer from local draft state.
pub fn view(state: &State, min_height: u16) -> Element<'_, Message> {
    let tokens = ThemeTokens::default();
    let height = composer_height(&state.draft, min_height);
    let submit = send_action(state).map(Message::Action);
    let enter_submit = submit_action(state).map(Message::Action);
    let input = text_input("Write a message…", &state.draft)
        .size(14)
        .id(input_id())
        .on_input(Message::ComposerInput)
        .on_paste(Message::ComposerPaste)
        .on_submit_maybe(enter_submit)
        .padding([6, 4])
        .width(iced::Fill)
        .style(ThemeTokens::ghost_input(
            tokens.muted,
            tokens.text,
            tokens.accent,
        ));

    let mut top = Column::new().width(Length::Fill);
    if let Some(id) = state.reply_to {
        let snippet = state
            .open_messages()
            .iter()
            .find(|message| message.id == id)
            .map_or_else(
                || format!("Message {id}"),
                |message| crate::sidebar::ellipsis(&message.text, 40),
            );
        top = top.push(banner(
            "Replying",
            &snippet,
            &tokens,
            Message::Action(UserAction::CancelReply),
        ));
    }
    if let Some(id) = state.editing {
        let snippet = state
            .open_messages()
            .iter()
            .find(|message| message.id == id)
            .map_or_else(
                || format!("Message {id}"),
                |message| crate::sidebar::ellipsis(&message.text, 40),
            );
        top = top.push(banner(
            "Editing",
            &snippet,
            &tokens,
            Message::Action(UserAction::CancelEdit),
        ));
    }

    // Flat bottom bar: ghost attach at the
    // left edge of the bar, transparent field, ghost emoji, and the
    // mic/send slot — round accent send only when there is text to
    // send, ghost mic otherwise (voice recording is Phase B).
    let send_slot: Element<'_, Message> = if submit.is_some() {
        button(
            container(icons::icon("send", 20).style(|_, _| svg::Style {
                color: Some(iced::Color::WHITE),
            }))
            .center(38),
        )
        .width(38)
        .height(38)
        .padding(0)
        .on_press_maybe(submit)
        .style(ThemeTokens::round_button(tokens.accent, tokens.text))
        .into()
    } else {
        button(
            container(icons::icon("mic", 22).style(move |_, _| svg::Style {
                color: Some(tokens.muted),
            }))
            .center(38),
        )
        .width(38)
        .height(38)
        .padding(0)
        .style(ThemeTokens::flat_button(tokens.header_bg, tokens.muted))
        .into()
    };
    let controls = row![
        button(
            container(icons::icon("paperclip", 22).style(move |_, _| svg::Style {
                color: Some(tokens.muted)
            }))
            .center(38)
        )
        .width(38)
        .height(38)
        .padding(0)
        .on_press(Message::PickFile)
        .style(ThemeTokens::flat_button(tokens.header_bg, tokens.muted)),
        input,
        // Hand-drawn outline smiley SVG: the ☺ glyph rendered as a
        // colour emoji through the Windows color-font fallback even
        // with U+FE0E.
        button(
            container(icons::icon("smile", 22).style(move |_, _| svg::Style {
                color: Some(tokens.muted)
            }))
            .center(38)
        )
        .width(38)
        .height(38)
        .padding(0)
        .on_press(Message::Action(UserAction::ToggleEmoji))
        .style(ThemeTokens::flat_button(tokens.header_bg, tokens.muted)),
        send_slot,
    ]
    .width(Length::Fill)
    .align_y(iced::Center)
    .spacing(2)
    .padding([0, 6]);

    top.push(
        container(controls)
            .width(Length::Fill)
            .center_y(height)
            .style(ThemeTokens::panel(tokens.header_bg)),
    )
    .into()
}

fn submit_action(state: &State) -> Option<UserAction> {
    if !state.settings.send_by_enter {
        return None;
    }
    send_action(state)
}

fn send_action(state: &State) -> Option<UserAction> {
    let chat = state.selected.filter(|_| !state.draft.trim().is_empty())?;
    let text = state.draft.clone();
    Some(match state.editing {
        Some(id) => UserAction::Edit { chat, id, text },
        None => UserAction::Send {
            chat,
            text,
            reply_to: state.reply_to,
        },
    })
}

fn composer_height(draft: &str, min_height: u16) -> u32 {
    let base = u32::from(min_height.max(36));
    if draft.is_empty() {
        return base;
    }
    let extra = u32::try_from(draft.matches('\n').take(9).count()).unwrap_or(9);
    base.saturating_add(extra * 18).min(160)
}

fn banner<'a>(
    title: &str,
    detail: &str,
    tokens: &ThemeTokens,
    close: Message,
) -> Element<'a, Message> {
    row![
        text(format!("{title} — {detail}"))
            .size(12)
            .color(tokens.link),
        button(text("✕").size(12).color(tokens.muted))
            .on_press(close)
            .style(ThemeTokens::flat_button(tokens.header_bg, tokens.muted)),
    ]
    .spacing(6)
    .into()
}

const CELL: u32 = 62;
fn picker_columns(chat_width: u32) -> usize {
    (chat_width.saturating_sub(36) / CELL).clamp(1, 5) as usize
}

pub fn emoji_panel<'a>(
    state: &'a State,
    tokens: &ThemeTokens,
    tab: EmojiTab,
    chat_width: u32,
) -> Element<'a, Message> {
    let columns = picker_columns(chat_width);
    let mut panel = Column::new().width(iced::Fill);
    let mut tabs = row![].spacing(4);
    for candidate in EmojiTab::ALL {
        let active = candidate == tab;
        tabs = tabs.push(
            button(text(candidate.label()).size(12).color(if active {
                tokens.text
            } else {
                tokens.muted
            }))
            .on_press(Message::SelectEmojiTab(candidate))
            .style(ThemeTokens::flat_button(
                if active {
                    tokens.accent
                } else {
                    tokens.header_bg
                },
                tokens.text,
            )),
        );
    }
    match tab {
        EmojiTab::Emoji => {
            for category in [
                Category::Smileys,
                Category::Gestures,
                Category::Hearts,
                Category::Objects,
            ] {
                panel = panel.push(text(category.label()).size(11).color(tokens.muted));
                let mut line = row![];
                for emoji in emoji::search("")
                    .into_iter()
                    .filter(|emoji| emoji.category == category)
                {
                    line = line.push(
                        button(text(emoji.glyph).size(18))
                            .on_press(Message::Action(UserAction::InsertEmoji(
                                emoji.glyph.to_owned(),
                            )))
                            .style(ThemeTokens::flat_button(tokens.header_bg, tokens.text)),
                    );
                }
                panel = panel.push(line.wrap());
            }
        }
        EmojiTab::Gifs => {
            // No GIF search call is wired in the adapter yet; say so
            // plainly instead of rendering a dead search box.
            panel = panel.push(
                text("GIF search is not available yet")
                    .size(12)
                    .color(tokens.muted),
            );
        }
        EmojiTab::Stickers => {}
    }
    if tab == EmojiTab::Stickers && !state.stickers.is_empty() {
        for chunk in state.stickers.chunks(columns) {
            let mut line = row![];
            for sticker in chunk {
                let action = state.selected.map(|chat| {
                    Message::Action(UserAction::SendSticker {
                        chat,
                        sticker: sticker.clone(),
                    })
                });
                let tile: Element<'_, Message> = match state.sticker_images.get(&sticker.remote_id)
                {
                    Some(raster) => image(crate::avatar::handle_plain(raster))
                        .width(54)
                        .height(54)
                        .content_fit(iced::ContentFit::Contain)
                        .into(),
                    None => text(if sticker.emoji.is_empty() {
                        "Sticker"
                    } else {
                        &sticker.emoji
                    })
                    .size(if sticker.emoji.is_empty() { 11 } else { 24 })
                    .into(),
                };
                line = line.push(
                    button(container(tile).center(CELL))
                        .padding(0)
                        .on_press_maybe(action)
                        .style(ThemeTokens::flat_button(tokens.header_bg, tokens.text)),
                );
            }
            panel = panel.push(line);
        }
    } else if tab == EmojiTab::Stickers {
        panel = panel.push(text("No stickers available").size(12).color(tokens.muted));
    }
    let mut content = scrollable(panel).height(iced::Fill);
    if tab == EmojiTab::Stickers {
        content = content.on_scroll(move |viewport| {
            let start = (viewport.absolute_offset().y / CELL as f32) as usize * columns;
            Message::Action(UserAction::StickerWindow(start))
        });
    }
    let mut body = iced::widget::column![tabs.wrap()];
    if tab == EmojiTab::Stickers
        && !state.settings.auto_download_media
        && !state.stickers.is_empty()
    {
        body = body.push(
            button(text("Load visible previews").size(12))
                .on_press(Message::Action(UserAction::LoadStickerPreviews))
                .style(ThemeTokens::flat_button(tokens.header_bg, tokens.link)),
        );
    }
    container(body.push(content).spacing(6))
        .width(chat_width.saturating_sub(12).min(334))
        .height(348)
        .clip(true)
        .padding(6)
        .style(ThemeTokens::panel(tokens.header_bg))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submitting_while_editing_targets_the_existing_message() {
        let mut state = State::new();
        state.selected = Some(10);
        state.draft = "updated".into();
        state.editing = Some(42);
        assert_eq!(
            submit_action(&state),
            Some(UserAction::Edit {
                chat: 10,
                id: 42,
                text: "updated".into()
            })
        );
    }

    #[test]
    fn enter_only_sends_when_the_preference_is_on() {
        let mut state = State::new();
        state.selected = Some(10);
        state.draft = "hello".into();
        assert!(submit_action(&state).is_some());

        state.settings.send_by_enter = false;
        assert_eq!(submit_action(&state), None);
        assert_eq!(
            send_action(&state),
            Some(UserAction::Send {
                chat: 10,
                text: "hello".into(),
                reply_to: None
            })
        );
    }

    #[test]
    fn composer_height_stays_within_bounds() {
        assert_eq!(composer_height("", 52), 52);
        assert_eq!(composer_height("Hello", 52), 52);
        assert_eq!(composer_height("", 20), 36);
        assert_eq!(composer_height("", 90), 90);
        assert_eq!(composer_height("a\nb\nc\nd\ne\nf\ng\nh", 52), 160);
    }

    #[test]
    fn composer_builds_mic_slot_empty_and_send_slot_with_text() {
        let mut state = State::new();
        state.selected = Some(10);
        let _ = view(&state, 52);
        assert!(send_action(&state).is_none());
        state.draft = "hello".into();
        let _ = view(&state, 52);
        assert!(send_action(&state).is_some());
    }

    #[test]
    fn picker_grid_fits_narrow_and_wide_chats() {
        assert_eq!(picker_columns(160), 2);
        assert_eq!(picker_columns(760), 5);
        assert_eq!(picker_columns(0), 1);
    }

    #[test]
    fn composer_builds_with_stickers_in_the_open_panel() {
        let mut state = State::new();
        state.selected = Some(10);
        state.emoji_open = true;
        state.stickers = vec![tg_app::model::StickerRef {
            emoji: "🐱".into(),
            has_preview: true,
            remote_id: "remote-cat".into(),
            width: 512,
            height: 512,
        }];
        let _ = emoji_panel(&state, &ThemeTokens::default(), EmojiTab::Stickers, 540);
    }

    #[test]
    fn emoji_panel_builds_for_every_tab() {
        let mut state = State::new();
        state.selected = Some(10);
        state.emoji_open = true;
        for tab in EmojiTab::ALL {
            for width in [140, 720] {
                let _ = emoji_panel(&state, &ThemeTokens::default(), tab, width);
            }
        }
        assert_eq!(EmojiTab::default(), EmojiTab::Emoji);
        assert_eq!(
            EmojiTab::ALL.map(super::EmojiTab::label),
            ["Emoji", "Stickers", "GIFs"]
        );
    }

    #[test]
    fn semantic_icons_are_vendored() {
        for name in [
            "send",
            "mic",
            "smile",
            "paperclip",
            "search",
            "map-pin",
            "archive",
            "pencil",
            "x",
        ] {
            assert!(icons::path(name).exists(), "missing {name}");
        }
    }
}
