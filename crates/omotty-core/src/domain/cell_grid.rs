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
    fn a_point_beside_the_cells_is_taken_to_the_nearest_one() {
        assert_eq!(cell(0.0, 0.0), (0, 0));
        assert_eq!(cell(900.0, 30.0), (1, 4));
        assert_eq!(cell(110.0, 900.0), (2, 1));
    }
}
