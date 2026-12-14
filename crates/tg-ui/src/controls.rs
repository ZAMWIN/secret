//! Shared modal controls ported from `tdesktop/lib_ui` widget specs
//! (port plan Track 1): pill toggle switch, checkbox and slider as
//! button/slider compositions in our token palette. Views stay pure:
//! every control emits the caller's `Message`, no local state.

use iced::widget::{button, container, slider, text, Space};
use iced::{color, Color, Element, Fill};

use crate::message::Message;
use crate::theme::ThemeTokens;

/// Pill toggle switch (44×24): accent track with a white knob when
/// on, grey track with a muted knob when off (owner 7.5.3
/// Notifications/Advanced screenshots).
#[must_use]
pub fn toggle(on: bool, message: Message, tokens: &ThemeTokens) -> Element<'static, Message> {
    let track = if on {
        tokens.accent
    } else {
        color!(0x4a, 0x5a, 0x6e)
    };
    let knob_color = if on {
        tokens.text
    } else {
        color!(0xb8, 0xc4, 0xd4)
    };
    let knob = container(Space::new())
        .width(18)
        .height(18)
        .style(ThemeTokens::avatar(knob_color));
    let inner = container(knob)
        .width(Fill)
        .height(Fill)
        .align_x(if on {
            iced::alignment::Horizontal::Right
        } else {
            iced::alignment::Horizontal::Left
        })
        .align_y(iced::alignment::Vertical::Center);
    button(inner)
        .width(44)
        .height(24)
        .padding(3)
        .on_press(message)
        .style(move |_theme, _status| button::Style {
            background: Some(track.into()),
            border: iced::Border {
                radius: 999.0.into(),
                ..iced::Border::default()
            },
            ..button::Style::default()
        })
        .into()
}

/// Square checkbox (20×20, 5px radius): filled accent with a white
/// check when on, divider outline when off.
#[must_use]
pub fn checkbox(
    checked: bool,
    message: Message,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    let content: Element<'static, Message> = if checked {
        container(text("✓").size(13).color(Color::WHITE))
            .center(20)
            .into()
    } else {
        Space::new().width(20).height(20).into()
    };
    let background = if checked {
        Some(tokens.accent.into())
    } else {
        None
    };
    let border_color = tokens.divider;
    button(content)
        .width(20)
        .height(20)
        .padding(0)
        .on_press(message)
        .style(move |_theme, _status| button::Style {
            background,
            border: iced::Border {
                radius: 5.0.into(),
                width: if checked { 0.0 } else { 1.5 },
                color: border_color,
            },
            ..button::Style::default()
        })
        .into()
}

/// Font-scale slider (50–200%, snapped to 5-point steps): accent
/// filled rail, circular accent handle (port 1.3).
#[must_use]
pub fn percent_slider(percent: u16, tokens: &ThemeTokens) -> Element<'static, Message> {
    let accent = tokens.accent;
    let rail_off = color!(0x3d, 0x4a, 0x5a);
    slider(50.0_f32..=200.0_f32, f32::from(percent), move |value| {
        let snapped = (value / 5.0_f32).round() * 5.0_f32;
        Message::SetFontPercent(snapped as u16)
    })
    .step(5.0_f32)
    .width(Fill)
    .style(move |_theme, _status| slider::Style {
        rail: slider::Rail {
            backgrounds: (accent.into(), rail_off.into()),
            width: 4.0,
            border: iced::Border {
                radius: 999.0.into(),
                ..iced::Border::default()
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 8.0 },
            background: accent.into(),
            border_width: 2.0,
            border_color: Color::WHITE,
        },
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_build_in_both_states() {
        let tokens = ThemeTokens::default();
        let _ = toggle(true, Message::ToggleSendByEnter, &tokens);
        let _ = toggle(false, Message::ToggleSendByEnter, &tokens);
        let _ = checkbox(true, Message::ToggleShowViews, &tokens);
        let _ = checkbox(false, Message::ToggleShowViews, &tokens);
        let _ = percent_slider(100, &tokens);
        let _ = percent_slider(175, &tokens);
    }
}
