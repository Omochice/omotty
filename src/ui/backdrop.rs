//! Painting of the background of a pane, which what lies behind the window may show through.

use egui::{Color32, Painter, Rect, Shape};

/// Fills `rect`, given in points, with `color` as opaque as `opacity` says, from 0 to 1.
pub fn paint(painter: &Painter, rect: Rect, color: Color32, opacity: f32) {
    // Cleared first, as the window behind the panes is as translucent as they are, and one layer over the other would let less through than the space between the columns does.
    painter.add(Shape::Clear(rect));
    painter.rect_filled(rect, 0.0, color.gamma_multiply(opacity));
}
