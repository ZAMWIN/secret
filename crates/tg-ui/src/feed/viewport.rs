//! Bottom-anchored row geometry. Measurements replace estimates as rows enter the window.

use std::ops::Range;

/// Centre a short target or show the start of an oversized row.
pub(super) fn jump_offset(heights: &[f32], index: usize, viewport: f32) -> f32 {
    let Some((&height, rest)) = heights.get(index..).and_then(|rows| rows.split_first()) else {
        return 0.;
    };
    let below = rest.iter().sum::<f32>();
    let spare = viewport - height;
    (below - if spare > 0. { spare / 2. } else { spare }).max(0.)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Viewport {
    pub bottom: f32,
    pub height: f32,
}

impl Viewport {
    /// Update recency for visible images before prefetching their neighbours.
    pub fn media_rows(self, heights: &[f32]) -> impl Iterator<Item = usize> {
        let visible = self.rows(heights, 0.);
        let near = self.rows(heights, 300.);
        visible
            .clone()
            .chain((near.start..visible.start).rev())
            .chain(visible.end..near.end)
    }

    pub fn rows(self, heights: &[f32], margin: f32) -> Range<usize> {
        let total: f32 = heights.iter().sum();
        let bottom = self.bottom.min((total - self.height).max(0.)).max(0.);
        let mut end = heights.len();
        let mut below = 0.;
        while end > 0 && below + heights[end - 1] <= bottom - margin {
            end -= 1;
            below += heights[end];
        }
        let mut start = end;
        while start > 0 && below < bottom + self.height + margin {
            start -= 1;
            below += heights[start];
        }
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tall_rows_intersect_both_edges_and_large_offsets_clamp_after_paging() {
        let rows = [32., 1800., 20., 50., 50.];
        let mut view = Viewport {
            bottom: 0.,
            height: 100.,
        };
        assert_eq!(view.rows(&rows, 0.), 3..5);
        assert_eq!(view.rows(&rows, 32.), 1..5);
        view.bottom = 500.;
        assert_eq!(view.rows(&rows, 200.), 1..2);
        view.bottom = 50_000.;
        assert_eq!(view.rows(&rows, 0.), 0..2);
        assert_eq!(view.rows(&[], 0.), 0..0);
        view.height = 3000.;
        assert_eq!(view.rows(&rows, 0.), 0..5);
    }
}
