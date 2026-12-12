//! Where things are on a page, in device pixels from the page's top-left corner.

/// A position on a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Pixels right of the page's left edge.
    pub x: f64,
    /// Pixels below the page's top edge.
    pub y: f64,
}

/// An axis-aligned rectangle on a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub left: f64,
    /// The top edge.
    pub top: f64,
    /// How far the rectangle extends right of `left`.
    pub width: f64,
    /// How far the rectangle extends below `top`.
    pub height: f64,
}

impl Rect {
    /// The point halfway along both edges, where a click is surest to land on what the rectangle outlines.
    pub fn center(&self) -> Point {
        Point {
            x: self.left + self.width / 2.0,
            y: self.top + self.height / 2.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_center_is_halfway_along_both_edges() {
        let rect = Rect {
            left: 10.0,
            top: 20.0,
            width: 30.0,
            height: 40.0,
        };
        assert_eq!(rect.center(), Point { x: 25.0, y: 40.0 });
    }
}
