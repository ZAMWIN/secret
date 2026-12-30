//! Measure the destination before handing an absolute offset to Iced.

use super::{build_rows, Page, Rows, Viewport, OVERSCAN};
use crate::feed::{viewport::jump_offset, SCROLL_ID};
use iced::advanced::{
    layout,
    widget::{operation, Id, Operation, Tree},
};
use iced::{Rectangle, Renderer, Size, Vector};

impl Rows<'_> {
    // The native offset is measured from the bottom. Unmeasured cards below
    // the target can otherwise push it offscreen on the very next layout.
    pub(super) fn measure_jump(
        &self,
        page: &mut Page,
        renderer: &Renderer,
        width: f32,
        index: usize,
        height: f32,
    ) -> f32 {
        let limits = layout::Limits::with_compression(
            Size::ZERO,
            Size::new(width, f32::INFINITY),
            Size::new(false, true),
        );
        let mut measured = index;
        loop {
            let bottom = jump_offset(&page.heights, index, height);
            let end = (Viewport { bottom, height })
                .rows(&page.heights, OVERSCAN)
                .end
                .max(index + 1);
            if measured >= end {
                return bottom;
            }
            let mut rows = build_rows(self.messages, self.options.clone(), measured..end);
            let mut tree = Tree::new(rows.as_widget());
            let node = rows.as_widget_mut().layout(&mut tree, renderer, &limits);
            for (h, row) in page.heights[measured..end].iter_mut().zip(node.children()) {
                *h = row.size().height;
            }
            measured = end;
            page.needs_layout = true;
        }
    }
}

#[derive(Default)]
pub(super) struct Destination {
    pub(super) target: Option<(i64, i64, f32)>,
}
pub(super) struct JumpOffset(pub i64, pub i64, pub f32);

pub(in crate::feed) struct Jump {
    chat: i64,
    id: i64,
    height: f32,
    offset: Option<f32>,
}

impl Jump {
    pub fn new(chat: i64, id: i64) -> Self {
        Self {
            chat,
            id,
            height: 0.,
            offset: None,
        }
    }
}

impl<T: 'static> Operation<T> for Jump {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<T>)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        _: Vector,
        _: &mut dyn operation::Scrollable,
    ) {
        if id == Some(&Id::new(SCROLL_ID)) {
            self.height = bounds.height;
        }
    }

    fn custom(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn std::any::Any) {
        if let Some(request) = state.downcast_mut::<Destination>() {
            request.target = Some((self.chat, self.id, self.height));
        } else if let Some(&JumpOffset(chat, id, y)) = state.downcast_ref::<JumpOffset>() {
            if (self.chat, self.id) == (chat, id) {
                self.offset = Some(y);
            }
        }
    }

    fn finish(&self) -> operation::Outcome<T> {
        let Some(y) = self.offset else {
            return operation::Outcome::None;
        };
        operation::Outcome::Chain(Box::new(operation::scrollable::scroll_to(
            SCROLL_ID.into(),
            operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_requested_destination_can_finish_a_jump() {
        let mut jump = Jump::new(10, 3);
        for (chat, id) in [(11, 3), (10, 4), (10, 3)] {
            Operation::<()>::custom(
                &mut jump,
                None,
                Rectangle::default(),
                &mut JumpOffset(chat, id, 200.),
            );
            assert_eq!(jump.offset.is_some(), (chat, id) == (10, 3));
        }
    }
}
