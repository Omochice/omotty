//! Painting of the label one types to pick what it is over.

use egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, vec2};

const FILL: Color32 = Color32::from_rgb(0xf5, 0xd7, 0x6e);
const BORDER: Color32 = Color32::from_rgb(0xa0, 0x80, 0x00);

/// Paints `label` with its top-left corner at `at`, given in points.
pub fn paint(label: &str, painter: &Painter, at: Pos2) {
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::monospace(12.0), Color32::BLACK);
    let back = Rect::from_min_size(at, galley.size() + vec2(6.0, 2.0));
    painter.rect_filled(back, 2.0, FILL);
    painter.rect_stroke(back, 2.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    painter.galley(at + vec2(3.0, 1.0), galley, Color32::BLACK);
}
