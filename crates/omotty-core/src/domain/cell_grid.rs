//! Which cell of a terminal is at a point of the window.

use crate::domain::geometry::Point;
use crate::domain::screen_text::Position;

/// Where the cells of a terminal's screen are drawn, in device pixels of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellGrid {
    /// The top-left corner of the first cell.
    pub origin: Point,
    /// How wide a cell is.
    pub cell_width: f64,
    /// How high a cell is.
    pub cell_height: f64,
    /// How many rows there are.
    pub rows: usize,
    /// How many columns there are.
    pub cols: usize,
}

impl CellGrid {
    /// The cell at `at`, or the one nearest to it when it lies beside the cells.
    pub fn nearest_cell(&self, at: Point) -> Position {
        let index = |at: f64, from: f64, side: f64, count: usize| {
            // A cast saturates, so a point left of or above the cells comes out at the first one.
            (((at - from) / side.max(1.0)) as usize).min(count.saturating_sub(1))
        };
        Position {
            row: index(at.y, self.origin.y, self.cell_height, self.rows),
            col: index(at.x, self.origin.x, self.cell_width, self.cols),
        }
    }

    /// How far from where a button went down the pointer has to be for the hand to have moved it on purpose, in pixels.
    // By the cells rather than by a number of pixels, as those are as fine as the display happens to have them.
    pub fn tremble(&self) -> f64 {
        self.cell_width / 2.0
    }

    /// How far from one click the next one has to stay to go on from it, in pixels.
    // Further than the hand trembles with a button held, as nothing is dragged between two clicks and a click meant for the next row is still told apart.
    pub fn click_reach(&self) -> f64 {
        self.cell_height / 2.0
    }

    /// How many rows `at` lies above the cells, or below them when negative, where a part of a row counts as one.
    pub fn rows_beyond(&self, at: Point) -> i32 {
        let from_top = at.y - self.origin.y;
        let from_bottom = from_top - self.rows as f64 * self.cell_height;
        let rows = |pixels: f64| pixels / self.cell_height.max(1.0);
        if from_top < 0.0 {
            rows(-from_top).ceil() as i32
        } else if from_bottom >= 0.0 {
            -(rows(from_bottom).floor() as i32).saturating_add(1)
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: CellGrid = CellGrid {
        origin: Point { x: 100.0, y: 10.0 },
        cell_width: 8.0,
        cell_height: 16.0,
        rows: 3,
        cols: 5,
    };

    fn cell(x: f64, y: f64) -> (usize, usize) {
        let Position { row, col } = GRID.nearest_cell(Point { x, y });
        (row, col)
    }

    #[test]
    fn a_point_is_in_the_cell_drawn_around_it() {
        assert_eq!(cell(100.0, 10.0), (0, 0));
        assert_eq!(cell(107.9, 25.9), (0, 0));
        assert_eq!(cell(108.0, 26.0), (1, 1));
    }

    #[test]
    fn a_point_above_or_below_the_cells_is_as_many_rows_beyond_them_as_it_has_begun() {
        let beyond = |y| GRID.rows_beyond(Point { x: 0.0, y });
        assert_eq!([10.0, 57.9].map(beyond), [0, 0]);
        assert_eq!([9.9, -6.0, -6.1].map(beyond), [1, 1, 2]);
        assert_eq!([58.0, 73.9, 74.0].map(beyond), [-1, -1, -2]);
    }

    #[test]
    fn a_point_beside_the_cells_is_taken_to_the_nearest_one() {
        assert_eq!(cell(0.0, 0.0), (0, 0));
        assert_eq!(cell(900.0, 30.0), (1, 4));
        assert_eq!(cell(110.0, 900.0), (2, 1));
    }
}
