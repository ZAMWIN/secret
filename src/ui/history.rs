//! Feed model updates and pixel-based scroll anchoring.

use slint::{Model as _, ModelRc};

use super::{map_messages, map_one_message, AppWindow, ChatMessage};
use crate::tg::MessageInfo;

/// Keep the previously visible content in place when rows are inserted above it.
pub(super) fn prepend(window: &AppWindow, messages: &[MessageInfo]) {
    if messages.is_empty() {
        return;
    }
    let model = window.get_feed_messages();
    let anchor_id = window.get_feed_laid_out_tail_id();
    if window.get_feed_anchor_id() == 0 && anchor_id != 0 {
        window.set_feed_follow_end(false);
        window.set_feed_anchor_height(window.get_feed_laid_out_tail_height());
        window.set_feed_anchor_scroll(window.get_feed_scroll());
        window.set_feed_anchor_id(anchor_id);
    }
    prepend_rows(&model, map_messages(messages));
}

fn prepend_rows(model: &ModelRc<ChatMessage>, older: ModelRc<ChatMessage>) {
    let Some(last) = last_row(&older) else {
        return;
    };
    if let Some(mut first) = model.row_data(0) {
        decorate(Some(&last), &mut first);
        model.set_row_data(0, first);
    }
    for (index, bubble) in older.iter().enumerate() {
        let _ = model.insert_row(index, bubble);
    }
}

fn last_row(model: &ModelRc<ChatMessage>) -> Option<ChatMessage> {
    model
        .row_count()
        .checked_sub(1)
        .and_then(|i| model.row_data(i))
}

/// Append a row, leaving Slint to follow the tail if the reader is there.
pub(super) fn append(model: &ModelRc<ChatMessage>, message: &MessageInfo) {
    let mut bubble = map_one_message(message);
    decorate(last_row(model).as_ref(), &mut bubble);
    let _ = model.push_row(bubble);
}

/// Recompute layout at and after an updated row, keeping its unread boundary.
pub(super) fn replace(model: &ModelRc<ChatMessage>, row: usize, message: &MessageInfo) {
    if let Some(existing) = model.row_data(row) {
        let mut bubble = map_one_message(message);
        if existing.has_media && bubble.has_media && existing.is_sticker == bubble.is_sticker {
            bubble.image = existing.image;
            bubble.image_failed = existing.image_failed;
        }
        bubble.unread_before = existing.unread_before;
        decorate_row(model, row, bubble);
        if let Some(next) = model.row_data(row + 1) {
            decorate_row(model, row + 1, next);
        }
    }
}

/// Keep an unread or day marker if its bubble is removed.
pub(super) fn remove(model: &ModelRc<ChatMessage>, row: usize) {
    let Some(removed) = model.row_data(row) else {
        return;
    };
    let _ = model.remove_row(row);
    if let Some(mut next) = model.row_data(row) {
        next.unread_before |= removed.unread_before;
        decorate_row(model, row, next);
    }
}

fn decorate_row(model: &ModelRc<ChatMessage>, row: usize, mut bubble: ChatMessage) {
    let previous = row.checked_sub(1).and_then(|index| model.row_data(index));
    decorate(previous.as_ref(), &mut bubble);
    model.set_row_data(row, bubble);
}

pub(super) fn decorate(previous: Option<&ChatMessage>, bubble: &mut ChatMessage) {
    bubble.day = if previous.is_some_and(|row| row.day_key == bubble.day_key) {
        Default::default()
    } else {
        bubble.day_key.clone()
    };
    bubble.grouped = previous.is_some_and(|row| has_group(row, bubble));
}

fn has_group(previous: &ChatMessage, next: &ChatMessage) -> bool {
    const MAX_GAP_SECS: u32 = 5 * 60;
    !next.unread_before
        && previous.day_key == next.day_key
        && !next.sender_key.is_empty()
        && previous.sender_key == next.sender_key
        && previous.timestamp.abs_diff(next.timestamp) <= MAX_GAP_SECS
}

#[cfg(test)]
mod tests {
    use super::{has_group, prepend_rows, ChatMessage, ModelRc};
    use slint::{Model as _, VecModel};

    #[test]
    fn prepend_keeps_one_separator_and_preserves_unread_marker() {
        let bubble = |id, unread_before| ChatMessage {
            id,
            day: "Today".into(),
            day_key: "Today".into(),
            unread_before,
            ..Default::default()
        };
        let current = ModelRc::new(VecModel::from(vec![bubble(2, true)]));
        let older = ModelRc::new(VecModel::from(vec![bubble(1, false)]));
        prepend_rows(&current, older);
        let first = current.row_data(0).expect("prepended row");
        let second = current.row_data(1).expect("original row");
        assert_eq!((first.id, second.id), (1, 2));
        assert_eq!(first.day, "Today");
        assert!(second.day.is_empty());
        assert!(second.unread_before);
    }

    #[test]
    fn group_breaks_at_unread_day_sender_or_time_boundary() {
        let previous = ChatMessage {
            sender_key: "42".into(),
            day_key: "Today".into(),
            timestamp: 1_000,
            ..Default::default()
        };
        let mut next = ChatMessage {
            timestamp: 1_300,
            ..previous.clone()
        };
        assert!(has_group(&previous, &next));
        next.unread_before = true;
        assert!(!has_group(&previous, &next));
        next.unread_before = false;
        next.timestamp += 1;
        assert!(!has_group(&previous, &next));
        next.timestamp -= 1;
        next.sender_key = "23".into();
        assert!(!has_group(&previous, &next));
        next.sender_key = previous.sender_key.clone();
        next.day_key = "Tomorrow".into();
        assert!(!has_group(&previous, &next));
    }

    #[test]
    fn measured_feed_anchors_a_prepend_and_only_follows_appends_at_the_bottom() {
        use std::rc::Rc;

        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
        use slint::{ComponentHandle as _, LogicalPosition, PhysicalSize, Rgb8Pixel};

        struct TestPlatform(Rc<MinimalSoftwareWindow>);
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(self.0.clone())
            }
        }

        let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(TestPlatform(adapter.clone())))
            .expect("isolated Slint test platform");
        let window = super::AppWindow::new().expect("Slint window");
        window.show().expect("show test window");
        window.window().set_size(PhysicalSize::new(820, 500));
        window.set_screen(3);
        window.set_selected(0);
        let draw = || {
            let size = window.window().size();
            let mut pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
            window.window().request_redraw();
            adapter.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, size.width as usize);
            });
            slint::platform::update_timers_and_animations();
            pixels
        };
        let message = |id, text: &str| crate::tg::MessageInfo {
            id,
            text: text.into(),
            rich_text: text.into(),
            date: 1_700_000_000,
            is_outgoing: false,
            sender: None,
            date_label: "10:00".into(),
            random_id: 0,
            reply_to: None,
            failed: false,
            sent_at_ms: 0,
            is_read: true,
            media: None,
            media_path: None,
        };
        window.set_feed_messages(super::map_messages(&[message(1, "Short")]));
        let short_width = bubble_width(&draw(), 820);
        let short_row = window.get_feed_content_height();
        let wrapping_text = "A sentence with no embedded line breaks. ".repeat(17);
        window.set_feed_messages(super::map_messages(&[message(1, &wrapping_text)]));
        let long_width = bubble_width(&draw(), 820);
        assert!(short_width > 0 && short_width < long_width);
        assert!(
            long_width < 340,
            "bubble must stay within the chat pane: {long_width}px"
        );
        let narrow = window.get_feed_content_height();
        assert!(
            narrow > short_row + 2.0 * 14.0,
            "long text should wrap into multiple lines"
        );
        window.window().set_size(PhysicalSize::new(1260, 500));
        draw();
        assert!(
            window.get_feed_content_height() < narrow,
            "a wider pane should need fewer lines"
        );
        window.window().set_size(PhysicalSize::new(820, 500));
        let messages: Vec<_> = (10..30).map(|id| message(id, "Recent message")).collect();
        window.set_feed_follow_end(true);
        window.set_feed_messages(super::map_messages(&messages));
        draw();
        let viewport = || window.get_feed_content_height() + window.get_feed_bottom_offset();
        assert_eq!(window.get_feed_scroll(), window.get_feed_bottom_offset());
        let short = viewport();
        assert!(
            short > 300.0,
            "history should fill the chat pane: {short}px"
        );
        window.window().set_size(PhysicalSize::new(960, 680));
        draw();
        let tall = viewport();
        assert!(
            (tall - short - 180.0).abs() < 1.0,
            "history should stretch: {short}px -> {tall}px"
        );
        window.window().set_size(PhysicalSize::new(820, 500));
        draw();
        let before = window.get_feed_content_height();
        window.set_feed_chat("fixture-chat".into());
        window.set_has_older(true);
        window.on_feed_top_reached(|chat| assert_eq!(chat, "fixture-chat"));
        window.set_feed_scroll(-84.0);
        let scroll = |delta_y| {
            window
                .window()
                .dispatch_event(WindowEvent::PointerScrolled {
                    position: LogicalPosition::new(550.0, 150.0),
                    delta_x: 0.0,
                    delta_y,
                });
        };
        scroll(60.0);
        assert!(window.get_older_loading());
        let initial_scroll = window.get_feed_scroll();
        let long = "A longer message with wrapping. ".repeat(20);
        super::prepend(&window, &[message(9, &long)]);
        draw();
        let delta = window.get_feed_content_height() - before;
        assert!(delta > 0.0, "prepending must grow the laid-out feed");
        let anchored = window.get_feed_scroll();
        assert!(
            (anchored - initial_scroll + delta).abs() < 1.0,
            "anchor: {anchored}, original: {initial_scroll}, delta: {delta}"
        );
        let model = window.get_feed_messages();
        super::append(&model, &message(30, "New while reading"));
        super::prepend(&window, &[message(8, &long)]);
        super::append(&model, &message(31, "Another live message"));
        draw();
        let anchor = window.get_feed_scroll();
        assert!(
            (anchor - anchored + delta).abs() < 1.0,
            "live appends must not move the prepend anchor"
        );
        super::append(&model, &message(32, "New while reading"));
        draw();
        assert_eq!(window.get_feed_scroll(), anchor);
        let bottom_clicks = Rc::new(std::cell::Cell::new(0));
        let bottom_events = Rc::clone(&bottom_clicks);
        window.on_feed_bottom_reached(move |chat| {
            assert_eq!(chat, "fixture-chat");
            bottom_events.set(bottom_events.get() + 1);
        });
        use slint::platform::PointerEventButton;
        let position = LogicalPosition::new(749.0, 377.0);
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
        assert_eq!(window.get_feed_scroll(), window.get_feed_bottom_offset());
        assert_eq!(bottom_clicks.get(), 1);
        super::append(&model, &message(33, "New while following"));
        super::append(&model, &message(34, "Another message in the same frame"));
        draw();
        assert_eq!(window.get_feed_scroll(), window.get_feed_bottom_offset());
        window.invoke_jump_to_message(9);
        slint::platform::update_timers_and_animations();
        assert!(window.get_feed_scroll() > window.get_feed_bottom_offset());
        assert!(!window.get_feed_follow_end());
    }

    fn bubble_width(pixels: &[slint::Rgb8Pixel], window_width: usize) -> usize {
        // Longest run of the incoming bubble's exact fill color. The fixture
        // contains no other items with this color in either sidebar or header.
        let fill = slint::Rgb8Pixel {
            r: 0x18,
            g: 0x25,
            b: 0x33,
        };
        pixels
            .chunks_exact(window_width)
            .map(|row| {
                row.split(|pixel| *pixel != fill)
                    .map(<[_]>::len)
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    }
}
