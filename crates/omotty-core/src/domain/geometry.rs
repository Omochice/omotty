//! Where things are, in device pixels from the top-left corner of the page or the window they are in.

use std::ops::{Add, Sub};

/// A position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Pixels right of the left edge.
    pub x: f64,
    /// Pixels below the top edge.
    pub y: f64,
}

impl Point {
    /// How far it is to `other` as the crow flies, in pixels.
    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            x: self.x - other.x,
            y: self.y - other.y,
        }
    }
}

/// An axis-aligned rectangle.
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

    /// Whether `at` is in the rectangle, whose far edges are out of it.
    pub fn contains(&self, at: Point) -> bool {
        let inside = |at: f64, from: f64, extent: f64| from <= at && at < from + extent;
        inside(at.x, self.left, self.width) && inside(at.y, self.top, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_distance_of_two_points_is_that_of_the_straight_line_between_them() {
        let (here, there) = (Point { x: 1.0, y: 6.0 }, Point { x: 4.0, y: 2.0 });
        assert_eq!([here.distance(there), there.distance(here)], [5.0, 5.0]);
    }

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

    #[test]
    fn a_rectangle_contains_its_near_edges_and_not_its_far_ones() {
        let rect = Rect {
            left: 10.0,
            top: 20.0,
            width: 30.0,
            height: 40.0,
        };
        for (x, y, inside) in [
            (10.0, 20.0, true),
            (39.9, 59.9, true),
            (40.0, 30.0, false),
            (20.0, 60.0, false),
            (9.9, 30.0, false),
            (20.0, 19.9, false),
        ] {
            assert_eq!(rect.contains(Point { x, y }), inside, "{x}, {y}");
        }
    }
}
