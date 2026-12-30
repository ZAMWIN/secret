//! Inline cards for structured messages and centered chat events.

use iced::widget::{button, column, container, row, text, Column, Space};
use iced::{Center, Element, Fill};
use tg_app::model::{Message, MessageDetail, Poll};
use tg_app::UserAction;

use super::{bold_font, ThemeTokens, UiMessage};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_choice_keeps_wire_order_and_allows_unchecking() {
        let first = toggle(&[1, 3], 0);
        assert_eq!(first, [0, 1, 3]);
        assert_eq!(toggle(&first, 1), [0, 3]);
    }

    #[test]
    fn pin_shows_actor_excerpt_and_time_without_inventing_missing_content() {
        assert_eq!(
            pin_label("Ada", Some("First\n  line"), "14:05"),
            "Ada pinned: First line · 14:05"
        );
        assert_eq!(pin_label("", None, "14:05"), "Message pinned · 14:05");
        assert_eq!(pin_label("Ada", None, ""), "Ada pinned a message");
    }
}

fn toggle(selected: &[i32], id: i32) -> Vec<i32> {
    let mut next = selected.to_vec();
    match next.binary_search(&id) {
        Ok(index) => {
            next.remove(index);
        }
        Err(index) => next.insert(index, id),
    }
    next
}

pub(super) fn estimated_height(detail: &MessageDetail, line: f32) -> f32 {
    let rows = match detail {
        MessageDetail::Poll(p) => p.options.len() + 2 + usize::from(p.multiple),
        MessageDetail::Checklist { tasks, .. } => tasks.len() + 1,
        MessageDetail::Link { .. } => 4,
        MessageDetail::Info { body } => body.lines().count(),
        MessageDetail::Service | MessageDetail::Pin { .. } | MessageDetail::Sticker { .. } => 0,
    };
    (line + 7.0) * rows as f32
}

fn pin_label(actor: &str, excerpt: Option<&str>, clock: &str) -> String {
    let mut label = match (actor.is_empty(), excerpt) {
        (true, _) => "Message pinned".to_owned(),
        (false, Some(_)) => format!("{actor} pinned"),
        (false, None) => format!("{actor} pinned a message"),
    };
    if let Some(text) = excerpt {
        label.push_str(": ");
        label.push_str(&crate::sidebar::ellipsis(
            &text.split_whitespace().collect::<Vec<_>>().join(" "),
            64,
        ));
    }
    if !clock.is_empty() {
        label.push_str(" · ");
        label.push_str(clock);
    }
    label
}

pub(super) fn pin(
    message: &Message,
    target: i64,
    original: Option<&Message>,
    clock: &str,
    inset: bool,
    tokens: &ThemeTokens,
) -> Element<'static, UiMessage> {
    let excerpt = original.and_then(|m| {
        if m.text.trim().is_empty() || super::is_media_placeholder(m.media, &m.text) {
            m.media.map(tg_app::model::MediaKind::label)
        } else {
            Some(m.text.as_str())
        }
    });
    let label = pin_label(&message.sender_name, excerpt, clock);
    let pill = button(text(label).size(12).color(tokens.text))
        .padding([5, 10])
        .style(ThemeTokens::flat_button(tokens.date_pill_bg, tokens.text))
        .on_press_maybe(
            (target > 0).then_some(UiMessage::Action(UserAction::JumpTo {
                chat: message.chat_id,
                id: target,
            })),
        );
    container(container(pill).max_width(430))
        .padding(iced::Padding {
            left: super::ROW_SIDE_PADDING
                + if inset {
                    super::FEED_AVATAR_GUTTER
                } else {
                    0.0
                },
            right: super::ROW_RIGHT_PADDING,
            top: 6.0,
            bottom: 6.0,
        })
        .width(Fill)
        .into()
}

pub(super) fn service(
    message: &Message,
    tokens: &ThemeTokens,
    scale: u16,
) -> Element<'static, UiMessage> {
    let label = if message.sender_name.is_empty() {
        message.text.clone()
    } else {
        format!("{} · {}", message.sender_name, message.text)
    };
    let pill = container(
        text(label)
            .align_x(Center)
            .size(12.0 * f32::from(scale) / 100.0)
            .color(tokens.text),
    )
    .max_width(460)
    .padding([4, 12])
    .style(ThemeTokens::badge(tokens.date_pill_bg));
    container(pill).padding([6, 12]).center_x(Fill).into()
}

pub(super) fn view(
    message: &Message,
    detail: &MessageDetail,
    selected: Option<&[i32]>,
    tokens: &ThemeTokens,
    size: f32,
) -> Element<'static, UiMessage> {
    let mut body = Column::new().width(Fill).spacing(6);
    match detail {
        MessageDetail::Link {
            site,
            title,
            description,
            url,
            ..
        } => {
            let name = if site.is_empty() { url } else { site };
            body = body.push(
                text(name.clone())
                    .font(bold_font())
                    .size(size)
                    .color(tokens.link),
            );
            if !title.is_empty() && title != name {
                body = body.push(
                    text(title.clone())
                        .size(size)
                        .font(bold_font())
                        .color(tokens.text),
                );
            }
            if !description.is_empty() {
                body = body.push(
                    text(crate::sidebar::ellipsis(description, 320))
                        .size(size)
                        .color(tokens.text),
                );
            }
            let stripe = container(Space::new().width(3).height(Fill))
                .style(ThemeTokens::panel(tokens.link));
            // Let the text set the row height. The stripe fills only that space.
            let preview = row![stripe, body]
                .spacing(8)
                .width(Fill)
                .height(iced::Shrink);
            if crate::links::is_web_link(url) || crate::proxy_link::parse(url).is_some() {
                return button(preview)
                    .padding([6, 8])
                    .width(Fill)
                    .on_press(UiMessage::OpenUrl(crate::message::ProxyInput(url.clone())))
                    .style(ThemeTokens::flat_button(tokens.header_bg, tokens.text))
                    .into();
            }
            return preview.into();
        }
        MessageDetail::Poll(p) => return poll(message, p, selected, tokens, size),
        MessageDetail::Checklist { tasks, editable } => {
            let done = tasks.iter().filter(|item| item.done).count();
            body = body.push(
                text(format!("{done} of {} completed", tasks.len()))
                    .color(tokens.muted)
                    .size(size * 0.9),
            );
            for item in tasks {
                let mark: Element<'static, UiMessage> = if *editable && message.id > 0 {
                    crate::controls::checkbox(
                        item.done,
                        UiMessage::Action(UserAction::SetTask {
                            chat: message.chat_id,
                            id: message.id,
                            task: item.id,
                            done: !item.done,
                        }),
                        tokens,
                    )
                } else {
                    text(if item.done { "✓" } else { "○" })
                        .color(tokens.muted)
                        .width(20)
                        .into()
                };
                let label = text(item.text.clone()).size(size).color(if item.done {
                    tokens.muted
                } else {
                    tokens.text
                });
                body = body.push(row![mark, label].spacing(8).align_y(Center));
            }
        }
        MessageDetail::Info { body: note } => {
            body = body.push(text(note.clone()).size(size).color(tokens.link))
        }
        MessageDetail::Service | MessageDetail::Pin { .. } | MessageDetail::Sticker { .. } => {}
    }
    container(body).padding([6, 0]).into()
}

fn poll(
    message: &Message,
    p: &Poll,
    selected: Option<&[i32]>,
    tokens: &ThemeTokens,
    size: f32,
) -> Element<'static, UiMessage> {
    let chat = message.chat_id;
    let id = message.id;
    let current: Vec<i32> = p
        .options
        .iter()
        .enumerate()
        .filter(|(_, opt)| opt.chosen)
        .filter_map(|(i, _)| i32::try_from(i).ok())
        .collect();
    let selected = selected
        .filter(|_| p.multiple && !p.closed && !p.pending)
        .unwrap_or(&current);
    let privacy = if p.anonymous { "Anonymous" } else { "Public" };
    let mode = if p.closed {
        "Closed"
    } else if p.pending {
        "Sending…"
    } else if p.multiple {
        "Multiple answers"
    } else {
        "Single answer"
    };
    let mut body = column![text(format!("{privacy} · {mode}"))
        .size(size * 0.9)
        .color(tokens.muted)]
    .spacing(6)
    .width(Fill);
    for (index, option) in p.options.iter().enumerate() {
        let Ok(i) = i32::try_from(index) else {
            continue;
        };
        let marked = selected.contains(&i);
        let glyph = if p.correct == Some(index) {
            "✓"
        } else if p.quiz && option.chosen && p.correct.is_some() {
            "×"
        } else if marked {
            "●"
        } else {
            "○"
        };
        let color = if p.correct == Some(index) {
            tokens.online
        } else if p.quiz && option.chosen && p.correct.is_some() {
            tokens.danger
        } else {
            tokens.link
        };
        let mut line = row![
            text(glyph).size(size).color(color),
            text(option.text.clone())
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .width(Fill)
                .size(size)
                .color(tokens.text)
        ]
        .spacing(7);
        if let Some(count) = option.voters {
            line = line.push(
                text(super::compact_count(i64::from(count)))
                    .size(size * 0.85)
                    .color(tokens.muted),
            );
        }
        if let Some(value) = option.percent {
            line = line.push(
                text(format!("{value}%"))
                    .width(size * 2.8)
                    .align_x(iced::Right)
                    .size(size * 0.9)
                    .color(tokens.muted),
            );
        }
        let action = if p.multiple {
            UiMessage::PollSelection {
                chat,
                id,
                selected: toggle(selected, i),
            }
        } else {
            UiMessage::Action(UserAction::Vote {
                chat,
                id,
                options: vec![i],
            })
        };
        let bg = if message.outgoing {
            tokens.out_bubble
        } else {
            tokens.in_bubble
        };
        if id > 0 && p.can_submit(&[i]) && (p.multiple || !marked) {
            body = body.push(
                button(line)
                    .width(Fill)
                    .padding([3, 0])
                    .on_press(action)
                    .style(ThemeTokens::flat_button(bg, tokens.text)),
            );
        } else {
            body = body.push(line);
        }
        if let Some(value) = option.percent {
            let width = u16::try_from(value.clamp(0, 100)).unwrap_or_default();
            if width > 0 {
                let bar = container(Space::new().height(3))
                    .width(iced::Length::FillPortion(width))
                    .style(ThemeTokens::badge(color));
                let mut track = row![bar].width(Fill);
                if width < 100 {
                    track = track.push(Space::new().width(iced::Length::FillPortion(100 - width)));
                }
                body = body.push(track);
            }
        }
    }
    if !p.explanation.is_empty() {
        body = body.push(text(p.explanation.clone()).size(size).color(tokens.text));
    }
    if p.multiple && id > 0 && p.can_submit(selected) && selected != current {
        body = body.push(
            button(text("Vote").size(size))
                .on_press(UiMessage::Action(UserAction::Vote {
                    chat,
                    id,
                    options: selected.to_vec(),
                }))
                .style(ThemeTokens::flat_button(tokens.header_bg, tokens.link)),
        );
    }
    let unit = if p.voters == 1 { "vote" } else { "votes" };
    body = body.push(
        text(format!("{} {unit}", p.voters))
            .size(size * 0.9)
            .color(tokens.muted),
    );
    container(body).padding([6, 0]).into()
}
