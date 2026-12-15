//! Floating chat and message menus. Action order follows tdesktop's
//! history/view/history_view_context_menu.cpp (FillContextMenu, AddTopMessageActions,
//! AddMessageActions). Insets follow lib_ui/ui/widgets/widgets.style, menuWithIcons.

use iced::advanced::{layout, renderer, widget::Tree, Clipboard, Layout, Shell, Widget};
use iced::widget::{
    button, column, container, mouse_area, opaque, pin, row, scrollable, stack, text, Column, Row,
    Space,
};
use iced::{mouse, Center, Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme};
use tg_app::model::{MenuRights, Message, MessageDetail, SendState};
use tg_app::UserAction;

use crate::message::{ContextTarget, Message as UiMessage};
use crate::theme::ThemeTokens;

const WIDTH: f32 = 238.;
const ICON_LEFT: u32 = 15;
const TEXT_LEFT: u32 = 54;
const INSET: u16 = 5;
const RADIUS: u32 = 8;
const ROW: f32 = 36.;
const EDGE: f32 = 8.;
type Item = Element<'static, UiMessage>;

pub(crate) fn without_popup(base: Element<'_, UiMessage>) -> Element<'_, UiMessage> {
    // Keep the feed in the same stack slot when a popup replaces the listener.
    stack![base, Element::new(MenuAnchor)].into()
}

fn menu_pointer(event: &mouse::Event, cursor: mouse::Cursor) -> Option<UiMessage> {
    match event {
        // Rows open on right press, the header button on left release.
        mouse::Event::ButtonPressed(mouse::Button::Right)
        | mouse::Event::ButtonReleased(mouse::Button::Left) => {
            cursor.position().map(UiMessage::MenuPointer)
        }
        _ => None,
    }
}

/// Stack dispatches top first. Record window coordinates before a scrollable
/// translates the cursor and its child captures the click to open a menu.
struct MenuAnchor;

impl Widget<UiMessage, Theme, Renderer> for MenuAnchor {
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, UiMessage>,
        _: &Rectangle,
    ) {
        if let Event::Mouse(event) = event {
            if let Some(message) = menu_pointer(event, cursor) {
                shell.publish(message);
            }
        }
    }

    fn draw(
        &self,
        _: &Tree,
        _: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
    }
}

#[derive(Default)]
pub(crate) struct Popup {
    pub request: u64,
    pub anchor: Point,
    pub rights: Option<MenuRights>,
    pub failed: bool,
    pub emojis: Option<Vec<String>>,
    pub expanded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Reply,
    Edit,
    Pin,
    Unpin,
    Copy,
    CopyUrl,
    CopyLink,
    Forward,
    SelectText,
    Delete,
    Retry,
    Dismiss,
}

fn commands(m: &Message, p: MenuRights, pinned: bool) -> Vec<Command> {
    use Command::*;
    let local = m.id <= 0 || matches!(m.state, SendState::Sending | SendState::Failed);
    let copy = (local || p.copy) && !m.text.trim().is_empty();
    let mut items = Vec::new();
    if local {
        if m.state == SendState::Failed {
            items.push(Retry);
        }
        if copy {
            items.push(Copy);
        }
        if m.state == SendState::Failed {
            items.push(Dismiss);
        }
        return items;
    }
    if p.reply {
        items.push(Reply);
    }
    if p.edit && m.can_edit_text() {
        items.push(Edit);
    }
    if p.pin {
        items.push(if pinned { Unpin } else { Pin });
    }
    if copy {
        items.push(Copy);
    }
    if p.copy
        && matches!(m.detail.as_deref(),Some(MessageDetail::Link {url,..}) if !url.is_empty() && *url != m.text)
    {
        items.push(CopyUrl);
    }
    if p.link {
        items.push(CopyLink);
    }
    if p.forward {
        items.push(Forward);
    }
    if copy {
        items.push(SelectText);
    }
    if p.delete_self || p.revoke {
        items.push(Delete);
    }
    items
}

fn command(item: Command, m: &Message, t: &ThemeTokens) -> Item {
    use Command::*;
    let (chat, id) = (m.chat_id, m.id);
    let (icon, label, action) = match item {
        Reply => (
            "reply",
            "Reply",
            UiMessage::Action(UserAction::Reply { chat, id }),
        ),
        Edit => (
            "edit",
            "Edit",
            UiMessage::Action(UserAction::BeginEdit { chat, id }),
        ),
        Pin => (
            "pin",
            "Pin message",
            UiMessage::Action(UserAction::PinMessage { chat, id }),
        ),
        Unpin => (
            "unpin",
            "Unpin message",
            UiMessage::Action(UserAction::UnpinMessage { chat, id }),
        ),
        Copy => ("copy", "Copy text", UiMessage::Copy(m.text.clone())),
        CopyUrl => {
            let Some(MessageDetail::Link { url, .. }) = m.detail.as_deref() else {
                return Space::new().into();
            };
            ("link", "Copy link", UiMessage::Copy(url.clone()))
        }
        CopyLink => (
            "link",
            "Copy message link",
            UiMessage::Action(UserAction::CopyMessageLink { chat, id }),
        ),
        Forward => ("forward", "Forward", UiMessage::StartForward { chat, id }),
        SelectText => (
            "select",
            "Select text",
            UiMessage::OpenTextSelection {
                chat,
                id,
                text: m.text.clone(),
            },
        ),
        Delete => ("delete", "Delete", UiMessage::ConfirmDelete { chat, id }),
        Retry => (
            "forward",
            "Retry send",
            UiMessage::Action(UserAction::Retry { chat, id }),
        ),
        Dismiss => (
            "delete",
            "Dismiss",
            UiMessage::Action(UserAction::DismissFailed { chat, id }),
        ),
    };
    entry(icon, label, action, t)
}

pub(crate) fn entry(icon: &str, label: &'static str, action: UiMessage, t: &ThemeTokens) -> Item {
    let color = if icon == "delete" { t.danger } else { t.text };
    let glyph = crate::icons::td_icon(&format!("menu_{icon}__muted"), 24);
    button(
        row![
            container(glyph).width(TEXT_LEFT - ICON_LEFT),
            text(label).size(14).color(color)
        ]
        .align_y(Center)
        .height(Fill),
    )
    .height(ROW)
    .width(Fill)
    .padding(iced::Padding::ZERO.left(ICON_LEFT).right(10))
    .style(t.list_row(t.window_bg, false))
    .on_press(action)
    .into()
}

pub(crate) fn divider(t: &ThemeTokens) -> Item {
    container(
        container(Space::new().height(1))
            .width(Fill)
            .style(ThemeTokens::panel(t.divider)),
    )
    .padding([4, 0])
    .into()
}

fn placement(at: Point, size: Size, height: f32) -> Point {
    let axis = |cursor: f32, extent: f32, available: f32| {
        let start = if cursor + extent + EDGE <= available {
            cursor
        } else {
            cursor - extent
        };
        start.clamp(EDGE, (available - extent - EDGE).max(EDGE))
    };
    Point::new(
        axis(at.x, WIDTH, size.width),
        axis(at.y, height, size.height),
    )
}

pub(crate) fn layer<'a>(
    base: Element<'a, UiMessage>,
    panel: Item,
    at: Point,
    size: Size,
    height: f32,
    t: &ThemeTokens,
) -> Element<'a, UiMessage> {
    let height = (height + 2. * f32::from(INSET)).min((size.height - 2. * EDGE).max(1.));
    let at = placement(at, size, height);
    let bg = t.window_bg;
    let card = container(scrollable(panel).style(ThemeTokens::themed_scrollbar))
        .width(WIDTH.min((size.width - 2. * EDGE).max(1.)))
        .max_height(height)
        .padding([INSET, 0])
        .style(move |theme| {
            let mut style = ThemeTokens::card(bg, iced::Color::TRANSPARENT)(theme);
            style.border = iced::Border::default().rounded(RADIUS);
            style
        });
    let shield = mouse_area(Space::new().width(Fill).height(Fill))
        .on_press(UiMessage::CloseMenu)
        .on_right_press(UiMessage::CloseMenu)
        .on_scroll(|_| UiMessage::CloseMenu);
    stack![
        base,
        shield,
        pin(opaque(card)).position(at).width(Fill).height(Fill)
    ]
    .into()
}

pub(crate) fn view(m: &Message, popup: &Popup, pinned: bool, t: &ThemeTokens) -> (Item, f32) {
    let mut body = Column::new().width(Fill);
    let mut height = 0.;
    let local = m.id <= 0 || matches!(m.state, SendState::Sending | SendState::Failed);
    if !local {
        if let Some(emojis) = &popup.emojis {
            if !emojis.is_empty() {
                let mut strip = Row::new().spacing(2).align_y(Center);
                for emoji in emojis
                    .iter()
                    .take(if popup.expanded { emojis.len() } else { 5 })
                {
                    let chosen = m.reactions.iter().any(|r| r.chosen && r.emoji == *emoji);
                    strip =
                        strip.push(
                            button(container(text(emoji.clone()).size(21)).center(34))
                                .padding(0)
                                .style(t.list_row(
                                    if chosen { t.rail_active } else { t.window_bg },
                                    chosen,
                                ))
                                .on_press(UiMessage::Action(UserAction::React {
                                    chat: m.chat_id,
                                    id: m.id,
                                    emoji: emoji.clone(),
                                })),
                        );
                }
                if emojis.len() > 5 && !popup.expanded {
                    strip = strip.push(
                        button(container(text("⌄").size(20).color(t.muted)).center(34))
                            .padding(0)
                            .style(t.list_row(t.window_bg, false))
                            .on_press(UiMessage::ExpandReactions),
                    );
                }
                body = body
                    .push(container(strip.wrap()).padding([3, 10]))
                    .push(divider(t));
                let lines = if popup.expanded {
                    emojis.len().div_ceil(6)
                } else {
                    1
                };
                height += 15. + 36. * lines as f32;
            }
        }
    }
    let items = commands(m, popup.rights.unwrap_or_default(), pinned);
    if items.is_empty() && height == 0. {
        let status = if popup.failed {
            "Actions unavailable"
        } else if local {
            "Sending…"
        } else if popup.rights.is_some() {
            "No actions available"
        } else {
            "Loading actions…"
        };
        body = body.push(
            container(text(status).size(14).color(t.muted))
                .height(ROW)
                .center_x(Fill)
                .align_y(Center),
        );
        height += ROW;
    }
    for item in items {
        if matches!(item, Command::Delete | Command::Dismiss) && height > 0. {
            body = body.push(divider(t));
            height += 9.;
        }
        body = body.push(command(item, m, t));
        height += ROW;
    }
    (body.into(), height)
}

pub(crate) fn confirm(m: &Message, rights: MenuRights, t: &ThemeTokens) -> Item {
    let mut actions = row![
        Space::new().width(Fill),
        button(text("Cancel").color(t.link))
            .on_press(UiMessage::CloseMenu)
            .style(t.list_row(t.window_bg, false))
    ]
    .spacing(6);
    for (allowed, revoke, label) in [
        (rights.delete_self, false, "Delete for me"),
        (rights.revoke, true, "Delete for everyone"),
    ] {
        if allowed {
            actions = actions.push(
                button(text(label).color(t.danger))
                    .style(t.list_row(t.window_bg, false))
                    .on_press(UiMessage::Action(UserAction::Delete {
                        chat: m.chat_id,
                        id: m.id,
                        revoke,
                    })),
            );
        }
    }
    let preview = if m.text.is_empty() {
        m.media.map_or("Message", |kind| kind.label()).to_owned()
    } else {
        crate::sidebar::ellipsis(&m.text, 80)
    };
    container(
        column![
            text("Delete message?").size(18).color(t.text),
            text(preview).size(14).color(t.muted),
            actions.wrap()
        ]
        .spacing(18),
    )
    .width(460)
    .padding(20)
    .style(ThemeTokens::card(t.window_bg, t.divider))
    .into()
}

pub fn matches(target: Option<ContextTarget>, message: &Message) -> bool {
    target
        == Some(ContextTarget::Message {
            chat: message.chat_id,
            id: message.id,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_menu_keeps_the_scrolled_feed_mounted() {
        use iced::widget::lazy;
        let builds = std::cell::Cell::new(0);
        let feed = || -> Element<'_, UiMessage> {
            scrollable(lazy((), |_| {
                builds.set(builds.get() + 1);
                text("link preview")
            }))
            .into()
        };
        let mut tree = Tree::new(&without_popup(feed()));
        tree.diff(&layer(
            feed(),
            text("Copy").into(),
            Point::ORIGIN,
            Size::new(800., 600.),
            ROW,
            &ThemeTokens::default(),
        ));
        tree.diff(&without_popup(feed()));
        assert_eq!(builds.get(), 1);
    }

    #[test]
    fn pointer_motion_is_silent_and_menu_clicks_use_window_coordinates() {
        use iced::mouse::{Button, Cursor, Event};
        let position = Point::new(280., 163.);
        let cursor = Cursor::Available(position);
        assert!(menu_pointer(&Event::CursorMoved { position }, cursor).is_none());
        for event in [
            Event::ButtonPressed(Button::Right),
            Event::ButtonReleased(Button::Left),
        ] {
            assert!(
                matches!(menu_pointer(&event, cursor), Some(UiMessage::MenuPointer(at)) if at == position)
            );
        }
    }

    #[test]
    fn popup_flips_at_the_bottom_and_stays_inside_both_edges() {
        let size = iced::Size::new(700., 480.);
        let corner = placement(iced::Point::new(698., 478.), size, 300.);
        assert!(corner.x + WIDTH <= 700. && corner.y + 300. <= 478.);
        let top = placement(iced::Point::new(0., 0.), size, 300.);
        assert!(top.x >= 0. && top.y >= 0. && top.y < 20.);
        assert_eq!((ICON_LEFT, TEXT_LEFT, INSET, RADIUS), (15, 54, 5, 8));
    }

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
        let mut message = message;
        let rights = MenuRights {
            reply: true,
            copy: true,
            forward: true,
            delete_self: true,
            ..Default::default()
        };
        let items = commands(&message, rights, false);
        assert!(items.contains(&Command::Copy) && items.contains(&Command::Delete));
        assert!(!items.contains(&Command::Edit) && !items.contains(&Command::Pin));
        message.text.clear();
        message.state = SendState::Failed;
        message.id = -5;
        assert_eq!(
            commands(&message, rights, false),
            [Command::Retry, Command::Dismiss]
        );
    }
}
