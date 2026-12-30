//! Native scroll content with one keyed column for the visible rows and overscan.

use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc};

use iced::advanced::{
    layout, mouse, overlay, renderer,
    widget::{tree, Operation, Tree},
    Clipboard, Layout, Shell, Widget,
};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use super::{
    build_rows, estimate_row_heights, viewport::Viewport, FeedOptions, Message, UiMessage,
};
mod jump;
pub(super) use jump::Jump;
use jump::{Destination, JumpOffset};

const OVERSCAN: f32 = 540.;
const REFILL: f32 = 180.;

pub(super) struct Rows<'a> {
    pub messages: &'a [Message],
    pub options: FeedOptions<'a>,
    pub key: u64,
    // The scroll callback needs the same geometry as the renderer.
    pub heights: Rc<RefCell<Vec<f32>>>,
}

struct Page {
    key: Option<u64>,
    chat: Option<i64>,
    view: Viewport,
    range: Range<usize>,
    dimensions: (u32, u16),
    ids: Vec<i64>,
    estimates: Vec<f32>,
    heights: Vec<f32>,
    column: Element<'static, UiMessage>,
    child: Tree,
    needs_layout: bool,
}

impl Page {
    fn new() -> Self {
        Self {
            key: None,
            chat: None,
            view: Viewport {
                bottom: 0.,
                height: 720.,
            },
            range: 0..0,
            heights: Vec::new(),
            dimensions: (0, 0),
            ids: Vec::new(),
            estimates: Vec::new(),
            column: iced::widget::Space::new().into(),
            child: Tree::empty(),
            needs_layout: false,
        }
    }

    fn covers(&self, margin: f32) -> bool {
        let needed = self.view.rows(&self.heights, margin);
        self.range.start <= needed.start && self.range.end >= needed.end
    }

    fn refresh(&mut self, ids: Vec<i64>, estimates: Vec<f32>, dimensions: (u32, u16)) {
        let mut heights = estimates.clone();
        if dimensions == self.dimensions {
            let old: HashMap<_, _> = self
                .ids
                .iter()
                .zip(self.estimates.iter().zip(&self.heights))
                .collect();
            for (id, h) in ids.iter().zip(&mut heights) {
                if let Some(&(estimate, measured)) = old.get(id) {
                    if *h == *estimate {
                        *h = *measured;
                    }
                }
            }
        }
        self.dimensions = dimensions;
        self.ids = ids;
        self.estimates = estimates;
        self.heights = heights;
    }
}

impl Widget<UiMessage, Theme, Renderer> for Rows<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Page>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Page::new())
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let page = tree.state.downcast_mut::<Page>();
        let changed = page.key != Some(self.key);
        if changed {
            let chat = self.messages.first().map(|m| m.chat_id);
            if page.chat != chat {
                *page = Page::new();
                page.chat = chat;
            }
            page.key = Some(self.key);
            let estimates =
                estimate_row_heights(self.messages, self.options.chat_width, self.options.scale);
            page.refresh(
                self.messages.iter().map(|row| row.id).collect(),
                estimates,
                (self.options.chat_width, self.options.scale),
            );
        }
        page.needs_layout = false;
        let mut rebuild = changed || !page.covers(REFILL);
        let mut range = page.view.rows(&page.heights, OVERSCAN);
        let column = loop {
            if rebuild {
                page.range = range.clone();
                page.column = build_rows(self.messages, self.options.clone(), range.clone());
                page.child.diff(page.column.as_widget());
            }
            let node = page
                .column
                .as_widget_mut()
                .layout(&mut page.child, renderer, limits);
            for (i, row) in page.range.clone().zip(node.children()) {
                page.heights[i] = row.size().height;
            }
            if page.covers(REFILL) {
                break node;
            }
            // An estimate was too tall. Extend monotonically until the viewport is full.
            let needed = page.view.rows(&page.heights, OVERSCAN);
            range = needed.start.min(page.range.start)..needed.end.max(page.range.end);
            rebuild = true;
        };
        self.heights.borrow_mut().clone_from(&page.heights);
        let above: f32 = page.heights[..page.range.start].iter().sum();
        let below: f32 = page.heights[page.range.end..].iter().sum();
        let size = Size::new(column.size().width, above + column.size().height + below);
        layout::Node::with_children(size, vec![column.move_to(Point::new(0., above))])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, UiMessage>,
        viewport: &Rectangle,
    ) {
        let page = tree.state.downcast_mut::<Page>();
        let bounds = layout.bounds();
        page.view = Viewport {
            bottom: (bounds.y + bounds.height - viewport.y - viewport.height).max(0.),
            height: viewport.height,
        };
        if page.needs_layout || !page.covers(REFILL) {
            shell.invalidate_layout();
            shell.request_redraw();
        }
        if let Some(child) = layout.children().next() {
            page.column.as_widget_mut().update(
                &mut page.child,
                event,
                child,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let page = tree.state.downcast_ref::<Page>();
        if let Some(child) = layout.children().next() {
            page.column.as_widget().draw(
                &page.child,
                renderer,
                theme,
                style,
                child,
                cursor,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let page = tree.state.downcast_ref::<Page>();
        layout
            .children()
            .next()
            .map_or(mouse::Interaction::None, |child| {
                page.column.as_widget().mouse_interaction(
                    &page.child,
                    child,
                    cursor,
                    viewport,
                    renderer,
                )
            })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let page = tree.state.downcast_mut::<Page>();
        let mut request = Destination::default();
        operation.custom(None, layout.bounds(), &mut request);
        if let Some((chat, id, height)) = request
            .target
            .filter(|(chat, _, _)| Some(*chat) == page.chat)
        {
            if let Some(index) = page.ids.iter().position(|row| *row == id) {
                let y = self.measure_jump(page, renderer, layout.bounds().width, index, height);
                operation.custom(None, layout.bounds(), &mut JumpOffset(chat, id, y));
            }
        }
        if let Some(child) = layout.children().next() {
            page.column
                .as_widget_mut()
                .operate(&mut page.child, child, renderer, operation);
        }
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, UiMessage, Theme, Renderer>> {
        let page = tree.state.downcast_mut::<Page>();
        page.column.as_widget_mut().overlay(
            &mut page.child,
            layout.children().next()?,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests;
