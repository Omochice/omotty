//! The colors the cells of a terminal are seen in, which what is laid over them has to stand out from.

use std::collections::HashMap;

use egui::Color32;
use felis_render_core::display_list::Rect;
use omotty_core::domain::screen_text::RowSpan;
use omotty_core::domain::shade::{self, Color};

use crate::ui::picture::linear;

/// The colors behind the characters of a screen, as far as the cells have been shaded by now.
pub struct CellColors {
    /// The color of the cells no program colored.
    default: Color,
    /// The other cells, by row and column.
    cells: HashMap<(usize, usize), CellColor>,
}

/// The color behind the character in a cell.
#[derive(Debug, Clone, Copy)]
struct CellColor {
    /// Before anything was laid over it.
    ground: Color,
    /// With all that was laid over it since.
    shaded: Color,
}

impl CellColor {
    fn new(ground: Color) -> Self {
        Self {
            ground,
            shaded: ground,
        }
    }
}

impl CellColors {
    /// The colors of cells of `width` by `height` pixels that `rects` were painted over in turn, on a background of `default`.
    // Underlines, bar cursors and the scrollbar are among the rectangles, and only those that cover a cell in full are what is behind it.
    pub fn new(rects: &[Rect], [width, height]: [f32; 2], default: Color32) -> Self {
        let mut cells = HashMap::new();
        for rect in rects {
            let ground = CellColor::new(opaque(linear(rect.color)));
            let [x, y] = rect.origin_px;
            let [w, h] = rect.size_px;
            for row in covered(y, h, height) {
                for col in covered(x, w, width) {
                    cells.insert((row, col), ground);
                }
            }
        }
        Self {
            default: opaque(default),
            cells,
        }
    }

    /// Lays `shade` over the cells of `span`, in another color where it would not be seen, and names the color for each run of cells that got the same.
    pub fn shade(&mut self, span: RowSpan, shade: Color32) -> Vec<(RowSpan, Color32)> {
        let mut runs: Vec<(RowSpan, Color32)> = Vec::new();
        for col in span.first..=span.last {
            let cell = self
                .cells
                .entry((span.row, col))
                .or_insert(CellColor::new(self.default));
            let seen = shade::seen(shade.to_array(), cell.shaded, cell.ground);
            cell.shaded = shade::over(cell.shaded, seen);
            let [r, g, b, a] = seen;
            let color = Color32::from_rgba_premultiplied(r, g, b, a);
            match runs.last_mut() {
                Some((run, last)) if *last == color => run.last = col,
                _ => runs.push((
                    RowSpan {
                        row: span.row,
                        first: col,
                        last: col,
                    },
                    color,
                )),
            }
        }
        runs
    }
}

/// The cells of `side` pixels that lie in full between `start` and `length` pixels further on.
fn covered(start: f32, length: f32, side: f32) -> std::ops::Range<usize> {
    let first = (start / side).ceil() as usize;
    let end = ((start + length) / side).floor() as usize;
    first..end
}

fn opaque(color: Color32) -> Color {
    let [r, g, b, _] = color.to_array();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [f32; 4] = [1.0; 4];
    const SELECTION: Color32 = Color32::from_rgba_premultiplied(77, 77, 77, 77);
    const BLACK: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 77);

    /// A rectangle painted white.
    fn white(origin_px: [f32; 2], size_px: [f32; 2]) -> Rect {
        Rect {
            origin_px,
            size_px,
            color: WHITE,
        }
    }

    fn span(row: usize, first: usize, last: usize) -> RowSpan {
        RowSpan { row, first, last }
    }

    fn colors(rects: &[Rect]) -> CellColors {
        CellColors::new(rects, [10.0, 20.0], Color32::BLACK)
    }

    #[test]
    fn a_shade_changes_its_color_over_the_cells_it_would_not_be_seen_on() {
        let mut colors = colors(&[white([20.0, 20.0], [30.0, 20.0])]);
        assert_eq!(
            colors.shade(span(1, 0, 6), SELECTION),
            [
                (span(1, 0, 1), SELECTION),
                (span(1, 2, 4), BLACK),
                (span(1, 5, 6), SELECTION),
            ]
        );
        assert_eq!(
            colors.shade(span(0, 0, 6), SELECTION),
            [(span(0, 0, 6), SELECTION)]
        );
    }

    #[test]
    fn what_covers_a_cell_in_part_is_not_behind_it() {
        let underline = white([0.0, 18.0], [70.0, 2.0]);
        let scrollbar = white([64.0, 0.0], [6.0, 80.0]);
        assert_eq!(
            colors(&[underline, scrollbar]).shade(span(0, 0, 6), SELECTION),
            [(span(0, 0, 6), SELECTION)]
        );
    }

    #[test]
    fn a_shade_changes_its_color_over_one_laid_before_that_it_would_not_be_seen_on() {
        let mut colors = colors(&[]);
        colors.shade(span(0, 0, 0), SELECTION);
        let gray = Color32::from_rgba_premultiplied(40, 40, 40, 128);
        let white = Color32::from_rgba_premultiplied(128, 128, 128, 128);
        assert_eq!(
            colors.shade(span(0, 0, 1), gray),
            [(span(0, 0, 0), white), (span(0, 1, 1), gray)]
        );
    }
}
