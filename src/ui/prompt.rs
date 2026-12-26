//! A line of text the user types over a column.

use egui::text::{CCursor, CCursorRange};
use egui::{Color32, Rect, pos2, vec2};

const FILL: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
const CAPTION: Color32 = Color32::from_rgb(0x8a, 0xb4, 0xf8);

/// How tall a prompt is, in points.
pub const HEIGHT: f32 = 28.0;

/// Where a prompt along the bottom of `column` goes, in points.
pub fn along_bottom(column: Rect) -> Rect {
    Rect::from_min_size(
        pos2(column.left(), column.bottom() - HEIGHT),
        vec2(column.width(), HEIGHT),
    )
}

/// What a prompt asks for once the user is done with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAction {
    /// Enter was pressed in the prompt.
    Submit,
    /// The prompt lost the focus any other way.
    Dismiss,
}

/// What the UI keeps of a prompt between frames.
#[derive(Debug, Default)]
pub struct Prompt {
    /// Whether it was shown last frame, so that one that just opened is given the focus once.
    shown: bool,
}

impl Prompt {
    /// Shows the prompt at `bar`, editing `text`, and reports where it was shown and how it was left once it loses the focus.
    ///
    /// `caption` stands before the text, and `id` tells the prompt from all others.
    pub fn show(
        &mut self,
        id: egui::Id,
        ctx: &egui::Context,
        bar: Rect,
        caption: &str,
        text: &mut String,
    ) -> egui::InnerResponse<Option<PromptAction>> {
        let wants_focus = !std::mem::replace(&mut self.shown, true);
        let shown = show(id, ctx, bar, caption, text, wants_focus);
        // Reset here rather than left to the next frame without the prompt, because a key can reopen it before that frame, and the new one would then never ask for the focus.
        self.shown = shown.inner.is_none();
        shown
    }

    /// Notes that the prompt is not shown this frame.
    pub fn hide(&mut self) {
        self.shown = false;
    }
}

fn show(
    id: egui::Id,
    ctx: &egui::Context,
    bar: Rect,
    caption: &str,
    text: &mut String,
    wants_focus: bool,
) -> egui::InnerResponse<Option<PromptAction>> {
    let mut outcome = None;
    let shown = egui::Area::new(id)
        // A fade would need frames the event loop does not draw unless something changes.
        .fade_in(false)
        .order(egui::Order::Foreground)
        .fixed_pos(bar.min)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(FILL)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    ui.set_width(bar.width() - 12.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(caption).monospace().color(CAPTION));
                        let field = id.with("text");
                        if wants_focus {
                            // Before the field is added, which passes over all that was typed while it lacks the focus: a busy page can keep the window from painting for several letters.
                            ui.memory_mut(|memory| memory.request_focus(field));
                            select_all(ui.ctx(), field, text);
                        }
                        let response = ui.add(
                            egui::TextEdit::singleline(text)
                                .id(field)
                                .font(egui::TextStyle::Monospace)
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY),
                        );
                        let pressed = |key| ui.input(|input| input.key_pressed(key));
                        let left = if wants_focus {
                            pressed(egui::Key::Enter) || pressed(egui::Key::Escape)
                        } else {
                            response.lost_focus()
                        };
                        if left {
                            outcome = Some(if pressed(egui::Key::Enter) {
                                PromptAction::Submit
                            } else {
                                PromptAction::Dismiss
                            });
                        } else if wants_focus {
                            // Once more, as egui takes the focus from a field whose size it is only finding out.
                            response.request_focus();
                        }
                    });
                });
        });
    egui::InnerResponse::new(outcome, shown.response)
}

/// Selects the whole of `text` in the text field `id`, so that typing replaces it.
///
/// The field's state outlives the prompt, because a prompt keeps its id across openings, so without this the caret would stay where the last prompt left it.
fn select_all(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(text.chars().count()),
    )));
    state.store(ctx, id);
}
