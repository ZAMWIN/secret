use crate::core::{Color, Rectangle, Size};
use crate::graphics::compositor::{self, Information};
use crate::graphics::damage;
use crate::graphics::error::{self, Error};
use crate::graphics::{self, Shell, Viewport};
use crate::{Layer, Renderer, Settings};

use std::collections::VecDeque;
use std::num::NonZeroU32;

pub struct Compositor {
    context: softbuffer::Context<Box<dyn compositor::Display>>,
    settings: Settings,
}

pub struct Surface {
    window: softbuffer::Surface<
        Box<dyn compositor::Display>,
        Box<dyn compositor::Window>,
    >,
    clip_mask: tiny_skia::Mask,
    layer_stack: VecDeque<Vec<Layer>>,
    background_color: Color,
    max_age: u8,
}

impl crate::graphics::Compositor for Compositor {
    type Renderer = Renderer;
    type Surface = Surface;

    async fn with_backend(
        settings: graphics::Settings,
        display: impl compositor::Display,
        _compatible_window: impl compositor::Window,
        _shell: Shell,
        backend: Option<&str>,
    ) -> Result<Self, Error> {
        match backend {
            None | Some("tiny-skia") | Some("tiny_skia") => {
                Ok(new(settings.into(), display))
            }
            Some(backend) => Err(Error::GraphicsAdapterNotFound {
                backend: "tiny-skia",
                reason: error::Reason::DidNotMatch {
                    preferred_backend: backend.to_owned(),
                },
            }),
        }
    }

    fn create_renderer(&self) -> Self::Renderer {
        Renderer::new(
            self.settings.default_font,
            self.settings.default_text_size,
        )
    }

    fn create_surface<W: compositor::Window + Clone>(
        &mut self,
        window: W,
        width: u32,
        height: u32,
    ) -> Self::Surface {
        let window = softbuffer::Surface::new(
            &self.context,
            Box::new(window.clone()) as _,
        )
        .expect("Create softbuffer surface for window");

        let mut surface = Surface {
            window,
            clip_mask: tiny_skia::Mask::new(1, 1).expect("Create clip mask"),
            layer_stack: VecDeque::new(),
            background_color: Color::BLACK,
            max_age: 0,
        };

        if width > 0 && height > 0 {
            self.configure_surface(&mut surface, width, height);
        }

        surface
    }

    fn configure_surface(
        &mut self,
        surface: &mut Self::Surface,
        width: u32,
        height: u32,
    ) {
        surface
            .window
            .resize(
                NonZeroU32::new(width).expect("Non-zero width"),
                NonZeroU32::new(height).expect("Non-zero height"),
            )
            .expect("Resize surface");

        surface.clip_mask =
            tiny_skia::Mask::new(width, height).expect("Create clip mask");
        surface.layer_stack.clear();
    }

    fn information(&self) -> Information {
        Information {
            adapter: String::from("CPU"),
            backend: String::from("tiny-skia"),
        }
    }

    fn present(
        &mut self,
        renderer: &mut Self::Renderer,
        surface: &mut Self::Surface,
        viewport: &Viewport,
        background_color: Color,
        on_pre_present: impl FnOnce(),
    ) -> Result<(), compositor::SurfaceError> {
        present(
            renderer,
            surface,
            viewport,
            background_color,
            on_pre_present,
        )
    }

    fn screenshot(
        &mut self,
        renderer: &mut Self::Renderer,
        viewport: &Viewport,
        background_color: Color,
    ) -> Vec<u8> {
        screenshot(renderer, viewport, background_color)
    }
}

pub fn new(
    settings: Settings,
    display: impl compositor::Display,
) -> Compositor {
    #[allow(unsafe_code)]
    let context = softbuffer::Context::new(Box::new(display) as _)
        .expect("Create softbuffer context");

    Compositor { context, settings }
}

pub fn present(
    renderer: &mut Renderer,
    surface: &mut Surface,
    viewport: &Viewport,
    background_color: Color,
    on_pre_present: impl FnOnce(),
) -> Result<(), compositor::SurfaceError> {
    let physical_size = viewport.physical_size();

    let mut buffer = surface
        .window
        .buffer_mut()
        .map_err(|_| compositor::SurfaceError::Lost)?;

    let last_layers = {
        let age = buffer.age();

        surface.max_age = surface.max_age.max(age);
        surface.layer_stack.truncate(surface.max_age as usize);

        if age > 0 {
            surface.layer_stack.get(age as usize - 1)
        } else {
            None
        }
    };

    let damage = last_layers
        .and_then(|last_layers| {
            (surface.background_color == background_color).then(|| {
                damage::diff(
                    last_layers,
                    renderer.layers(),
                    |layer| vec![layer.bounds],
                    Layer::damage,
                )
            })
        })
        .unwrap_or_else(|| vec![Rectangle::with_size(viewport.logical_size())]);

    if damage.is_empty() {
        if let Some(last_layers) = last_layers {
            surface.layer_stack.push_front(last_layers.clone());
        }
    } else {
        surface.layer_stack.push_front(renderer.layers().to_vec());
        surface.background_color = background_color;

        let mut damage = damage::group(
            damage,
            Rectangle::with_size(viewport.logical_size()),
        );
        merge_scroll_damage(&mut damage);

        let mut pixels = tiny_skia::PixmapMut::from_bytes(
            bytemuck::cast_slice_mut(&mut buffer),
            physical_size.width,
            physical_size.height,
        )
        .expect("Create pixel map");

        renderer.draw(
            &mut pixels,
            &mut surface.clip_mask,
            viewport,
            &damage,
            background_color,
        );
    }

    on_pre_present();
    buffer.present().map_err(|_| compositor::SurfaceError::Lost)
}

// Local patch (see vendor/README.md): each rectangle replays layers and
// rebuilds clip masks. Combine dense damage while preserving sparse updates.
fn merge_scroll_damage(damage: &mut Vec<Rectangle>) {
    if damage.len() < 6 {
        return;
    }
    let bounds = damage.iter().fold(damage[0], |a, b| a.union(b));
    let area: f32 = damage.iter().map(Rectangle::area).sum();
    if bounds.area() <= 2.5 * area {
        damage.clear();
        damage.push(bounds);
    }
}

pub fn screenshot(
    renderer: &mut Renderer,
    viewport: &Viewport,
    background_color: Color,
) -> Vec<u8> {
    let size = viewport.physical_size();

    let mut offscreen_buffer: Vec<u32> =
        vec![0; size.width as usize * size.height as usize];

    let mut clip_mask = tiny_skia::Mask::new(size.width, size.height)
        .expect("Create clip mask");

    renderer.draw(
        &mut tiny_skia::PixmapMut::from_bytes(
            bytemuck::cast_slice_mut(&mut offscreen_buffer),
            size.width,
            size.height,
        )
        .expect("Create offscreen pixel map"),
        &mut clip_mask,
        viewport,
        &[Rectangle::with_size(Size::new(
            size.width as f32,
            size.height as f32,
        ))],
        background_color,
    );

    offscreen_buffer.iter().fold(
        Vec::with_capacity(offscreen_buffer.len() * 4),
        |mut acc, pixel| {
            const A_MASK: u32 = 0xFF_00_00_00;
            const R_MASK: u32 = 0x00_FF_00_00;
            const G_MASK: u32 = 0x00_00_FF_00;
            const B_MASK: u32 = 0x00_00_00_FF;

            let a = ((A_MASK & pixel) >> 24) as u8;
            let r = ((R_MASK & pixel) >> 16) as u8;
            let g = ((G_MASK & pixel) >> 8) as u8;
            let b = (B_MASK & pixel) as u8;

            acc.extend([r, g, b, a]);
            acc
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_scroll_damage_is_painted_once_but_sparse_updates_stay_local() {
        let bars: Vec<_> = (0..12)
            .map(|i| Rectangle {
                x: if i % 2 == 0 { 0.0 } else { 470.0 },
                y: i as f32 * 50.0,
                width: 460.0,
                height: 50.0,
            })
            .collect();
        let mut damage = bars.clone();
        merge_scroll_damage(&mut damage);
        assert_eq!(damage, [Rectangle::with_size(Size::new(930.0, 600.0))]);

        let mut sparse = bars.clone();
        for r in &mut sparse {
            r.width = 10.0;
            r.height = 10.0;
        }
        let original = sparse.clone();
        merge_scroll_damage(&mut sparse);
        assert_eq!(sparse, original);
        let mut hover = bars[..2].to_vec();
        merge_scroll_damage(&mut hover);
        assert_eq!(hover, bars[..2]);
    }

    #[test]
    fn merged_redraw_matches_full_frame_over_a_scaled_background() {
        use crate::core::renderer::{Quad, Renderer as _};
        use crate::core::{Font, Pixels};

        let viewport = Viewport::with_physical_size(Size::new(360, 240), 1.25);
        let full = Rectangle::with_size(viewport.logical_size());
        let mut renderer = Renderer::new(Font::DEFAULT, Pixels(16.0));
        let mut clip = tiny_skia::Mask::new(360, 240).expect("clip mask");
        let mut frame = tiny_skia::Pixmap::new(360, 240).expect("frame");
        let mut damage = Vec::new();
        for color in [Color::WHITE, Color::BLACK] {
            renderer.reset(full);
            renderer.fill_quad(
                Quad {
                    bounds: full,
                    ..Quad::default()
                },
                Color::from_rgba(0.5, 0.2, 0.1, 0.5),
            );
            damage.clear();
            for i in 0..8 {
                let bounds = Rectangle {
                    x: 8.0 + (i % 2) as f32 * 40.0,
                    y: 4.0 + i as f32 * 24.0,
                    width: 200.0,
                    height: 16.0,
                };
                renderer.fill_quad(
                    Quad {
                        bounds,
                        ..Quad::default()
                    },
                    color,
                );
                damage.push(bounds.expand(1.0));
            }
            if color == Color::WHITE {
                damage = vec![full];
            } else {
                merge_scroll_damage(&mut damage);
                assert_eq!(damage.len(), 1);
            }
            renderer.draw(
                &mut frame.as_mut(),
                &mut clip,
                &viewport,
                &damage,
                Color::BLACK,
            );
        }
        let mut reference =
            tiny_skia::Pixmap::new(360, 240).expect("reference");
        renderer.draw(
            &mut reference.as_mut(),
            &mut clip,
            &viewport,
            &[full],
            Color::BLACK,
        );
        assert!(frame.data() == reference.data());
    }
}
