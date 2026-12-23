//! The egui context of the window, set up the way omotty uses it.

use crate::ui::egui_fonts;

/// A context that draws its text in `family`, when that is installed.
pub fn new(family: Option<&str>) -> egui::Context {
    let egui = egui::Context::default();
    egui.set_fonts(egui_fonts::definitions(family));
    // A blinking cursor would need a redraw on a timer, which the event loop only does when something asks.
    egui.all_styles_mut(|style| style.visuals.text_cursor.blink = false);
    // The keys egui zooms with are those that change the font size of the terminals, and may be given to something else in the settings.
    egui.options_mut(|options| options.zoom_with_keyboard = false);
    egui
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, RawInput};

    use super::*;

    #[test]
    fn the_keys_that_change_the_font_size_of_terminals_do_not_zoom_the_rest() {
        let egui = new(None);
        for key in [Key::Equals, Key::Plus, Key::Minus, Key::Num0] {
            let press = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            };
            let input = RawInput {
                events: vec![press],
                ..RawInput::default()
            };
            for input in [input, RawInput::default()] {
                egui.run_ui(input, |_| {}).textures_delta.clear();
            }
            assert_eq!(egui.zoom_factor(), 1.0, "{key:?}");
        }
    }
}
