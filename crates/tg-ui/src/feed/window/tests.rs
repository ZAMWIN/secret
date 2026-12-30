//! Headless checks for native scroll, geometry and jumps.

use super::*;
use iced::advanced::{clipboard, renderer::Headless, widget::operation};

fn redraw(
    widget: &mut dyn Widget<UiMessage, Theme, Renderer>,
    tree: &mut Tree,
    node: &mut layout::Node,
    renderer: &Renderer,
    limits: &layout::Limits,
) {
    for _ in 0..3 {
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        widget.update(
            tree,
            &Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )),
            Layout::new(node),
            mouse::Cursor::Unavailable,
            renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(limits.max()),
        );
        if !shell.is_layout_invalid() {
            return;
        }
        *node = widget.layout(tree, renderer, limits);
    }
    panic!("viewport did not settle");
}

#[test]
fn native_scroll_and_jump_cover_the_viewport_after_resize_and_relayout() {
    let renderer = iced::futures::executor::block_on(Renderer::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia");
    let mut state = tg_app::state::State::new();
    state.selected = Some(10);
    state.messages.insert(
        10,
        (1..=500)
            .map(|id| {
                let mut row = super::super::tests::sample_message();
                row.id = id;
                row.date = id * 460;
                row.text = "row ".repeat((id % 8 + 1) as usize * 4);
                if (235..=260).contains(&id) {
                    row.text = "short".into();
                    row.detail = Some(std::sync::Arc::new(tg_app::model::MessageDetail::Link {
                        title: "Example".into(),
                        site: "Site".into(),
                        description: "WWWW ".repeat(64),
                        url: "https://example.com".into(),
                        above: false,
                    }));
                }
                if id % 9 == 0 {
                    row.media = Some(tg_app::model::MediaKind::Photo);
                    row.media_dimensions = Some((300, 500));
                    row.author_signature = "Fixture".into();
                }
                row
            })
            .collect(),
    );
    let mut tree = Tree::empty();
    for (width, height, scale) in [(620, 540., 100), (400, 880., 125)] {
        let size = Size::new(width as f32, height);
        let limits = layout::Limits::new(Size::ZERO, size);
        let mut feed = super::super::view(&state, 1, width, scale, None);
        let widget = feed.as_widget_mut();
        tree.diff(&*widget);
        let mut node = widget.layout(&mut tree, &renderer, &limits);
        for id in [500, 245, 231, 1, 450, 17, 500] {
            let mut jump = Jump::new(10, id);
            widget.operate(&mut tree, Layout::new(&node), &renderer, &mut jump);
            let operation::Outcome::Chain(mut scroll) = Operation::<()>::finish(&jump) else {
                panic!("missing target")
            };
            widget.operate(&mut tree, Layout::new(&node), &renderer, scroll.as_mut());
            redraw(widget, &mut tree, &mut node, &renderer, &limits);
            let page = tree.children[0].state.downcast_ref::<Page>();
            assert!(page.covers(0.));
            assert!(page.range.len() < 80);
            let rows = page.view.rows(&page.heights, 0.);
            assert!(
                page.ids[rows.clone()].contains(&id),
                "jump {id} showed {rows:?}"
            );
        }
    }
}

#[test]
fn prepending_history_keeps_the_bottom_anchor_and_switching_chat_resets_measurements() {
    let renderer = iced::futures::executor::block_on(Renderer::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia");
    let mut state = tg_app::state::State::new();
    let mut tree = Tree::empty();
    let size = Size::new(510., 420.);
    let limits = layout::Limits::new(Size::ZERO, size);
    let mut last_visible = vec![];
    for (rev, chat, first) in [(1, 10, 101), (2, 10, 1), (3, 11, 1)] {
        state.selected = Some(chat);
        state.messages.insert(
            chat,
            (first..=200)
                .map(|id| {
                    let mut row = super::super::tests::sample_message();
                    row.chat_id = chat;
                    row.id = id;
                    row.text = "row ".repeat(if chat == 10 { 8 } else { 32 });
                    row
                })
                .collect(),
        );
        let mut feed = super::super::view(&state, rev, 510, 100, None);
        let widget = feed.as_widget_mut();
        tree.diff(&*widget);
        let mut node = widget.layout(&mut tree, &renderer, &limits);
        if rev != 2 {
            let offset = if rev == 1 { 1650. } else { 0. };
            let mut scroll = operation::scrollable::scroll_to(
                super::super::SCROLL_ID.into(),
                operation::scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            );
            widget.operate(&mut tree, Layout::new(&node), &renderer, &mut scroll);
        }
        redraw(widget, &mut tree, &mut node, &renderer, &limits);
        let page = tree.children[0].state.downcast_ref::<Page>();
        assert_eq!(page.chat, Some(chat));
        let visible = &page.ids[page.view.rows(&page.heights, 0.)];
        match rev {
            1 => {
                assert_ne!(visible.last(), Some(&200));
                last_visible = visible.to_vec();
            }
            2 => assert_eq!(visible, last_visible),
            _ => assert_eq!(visible.last(), Some(&200)),
        }
    }
}

#[test]
fn retain_measurements_across_revisions_and_shift_by_message_id() {
    let mut page = Page::new();
    page.refresh(vec![5, 6, 7], vec![40., 50., 60.], (500, 100));
    page.heights[1] = 320.;
    page.refresh(vec![4, 5, 6], vec![30., 40., 50.], (500, 100));
    assert_eq!(page.heights, [30., 40., 320.]);
    page.refresh(vec![4, 5, 6], vec![30., 40., 50.], (420, 100));
    assert_eq!(page.heights, [30., 40., 50.]);
    page.heights[1] = 90.;
    page.refresh(vec![4, 5, 6], vec![30., 40., 50.], (420, 125));
    assert_eq!(page.heights, [30., 40., 50.]);
    page.heights[1] = 64.;
    page.refresh(vec![4, 5, 6], vec![30., 240., 50.], (420, 125));
    assert_eq!(page.heights, [30., 240., 50.], "decoded preview resized");
}

#[test]
fn jump_ignores_stale_chats_and_unloaded_messages() {
    let renderer = iced::futures::executor::block_on(Renderer::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia");
    let mut state = tg_app::state::State::new();
    state.selected = Some(10);
    state
        .messages
        .insert(10, vec![super::super::tests::sample_message()]);
    let mut feed = super::super::view(&state, 1, 510, 100, None);
    let widget = feed.as_widget_mut();
    let mut tree = Tree::new(&*widget);
    let limits = layout::Limits::new(Size::ZERO, Size::new(510., 420.));
    let node = widget.layout(&mut tree, &renderer, &limits);
    for (chat, id) in [(11, 1), (10, 2)] {
        let mut jump = Jump::new(chat, id);
        widget.operate(&mut tree, Layout::new(&node), &renderer, &mut jump);
        assert!(matches!(
            Operation::<()>::finish(&jump),
            operation::Outcome::None
        ));
    }
}
