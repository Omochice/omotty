//! Painting of a line of text over the bottom of a pane or of the window, telling the user what became of what it shows.

use egui::{Color32, FontId, Id, LayerId, Order, Painter, Rect, Ui, pos2, vec2};

const FILL: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
const TEXT: Color32 = Color32::from_rgb(0xf5, 0xa6, 0x23);
const FONT_SIZE: f32 = 13.0;
const PADDING: f32 = 6.0;

/// Paints `text` over the bottom of all that `ui` shows.
pub fn paint_over_window(text: &str, ui: &Ui) {
    // On a layer of its own, as the prompts over the pages lie above the one the strip is painted on.
    let layer = LayerId::new(Order::Tooltip, Id::unique("notice"));
    paint(text, &ui.ctx().layer_painter(layer), ui.max_rect());
}

/// Paints `text` over the bottom of `rect`, given in points, on as many lines as it takes.
pub fn paint(text: &str, painter: &Painter, rect: Rect) {
    let painter = painter.with_clip_rect(rect);
    let galley = painter.layout(
        text.to_owned(),
        FontId::proportional(FONT_SIZE),
        TEXT,
        (rect.width() - 2.0 * PADDING).max(0.0),
    );
    let height = galley.size().y + 2.0 * PADDING;
    let bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - height), rect.max);
    painter.rect_filled(bar, 0.0, FILL);
    painter.galley(bar.min + vec2(PADDING, PADDING), galley, TEXT);
}
