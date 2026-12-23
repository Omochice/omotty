//! The egui context of the window, set up the way omotty uses it.

use crate::ui::egui_fonts;

/// A context that draws its text in `family`, when that is installed.
pub fn new(family: Option<&str>) -> egui::Context {
    let egui = egui::Context::default();
    egui.set_fonts(egui_fonts::definitions(family));
    // A blinking cursor would need a redraw on a timer, which the event loop only does when something asks.
    egui.all_styles_mut(|style| style.visuals.text_cursor.blink = false);
    egui
}
