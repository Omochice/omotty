//! The prompt over the window that finds a column by its name.

use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, Color32, FontId, Id, Key, LayerId, Modifiers, Order, Rect, Ui, pos2, vec2};
use omotty_core::app::column_finder::ColumnFinder;

use crate::ui::prompt::{self, Prompt, PromptAction};
use crate::ui::strip_view::WindowApp;

const BACKGROUND: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
const SELECTED: Color32 = Color32::from_rgb(0x37, 0x37, 0x4d);
const TEXT: Color32 = Color32::from_rgb(0xd4, 0xd4, 0xd4);
const NUMBER: Color32 = Color32::from_rgb(0x8a, 0x8a, 0x8a);

const FONT_SIZE: f32 = 14.0;
const ROW: f32 = 24.0;
const PADDING: f32 = 8.0;
const NUMBER_WIDTH: f32 = 26.0;
const WIDEST: f32 = 800.0;
const MOST_ROWS: usize = 12;

/// What the UI keeps of the finder between frames.
#[derive(Default)]
pub struct FinderView {
    prompt: Prompt,
}

impl FinderView {
    /// Paints the finder of `app` over all that `ui` shows, if it is open, and hands `app` what was typed into it.
    ///
    /// Returns whether it was open.
    pub fn paint(&mut self, app: &mut WindowApp, ui: &Ui) -> bool {
        let Some(finder) = app.finder_mut() else {
            self.prompt.hide();
            return false;
        };
        match self.show(finder, ui) {
            Some(PromptAction::Submit) => app.submit_finder(),
            Some(PromptAction::Dismiss) => app.dismiss_finder(),
            None => return true,
        }
        // The strip under the finder was painted before the focus moved.
        ui.ctx().request_repaint();
        true
    }

    fn show(&mut self, finder: &mut ColumnFinder, ui: &Ui) -> Option<PromptAction> {
        keep_selection_keys_from_the_text(ui);
        let area = ui.max_rect();
        let bar = Rect::from_min_size(
            pos2(area.center().x, area.top() + area.height() * 0.2),
            vec2(0.0, prompt::HEIGHT),
        )
        .expand2(vec2((area.width() * 0.4).min(WIDEST / 2.0), 0.0));
        let mut typed = finder.typed().to_owned();
        let shown = self.prompt.show(
            Id::unique("finder prompt"),
            ui.ctx(),
            bar,
            "go to",
            &mut typed,
        );
        finder.narrow(typed);
        paint_matches(finder, ui, area, shown.response.rect);
        shown.inner
    }
}

/// Takes the keys that move the selection away from egui, which would move the caret with them.
fn keep_selection_keys_from_the_text(ui: &Ui) {
    ui.input_mut(|input| {
        for (modifiers, key) in [
            (Modifiers::NONE, Key::ArrowUp),
            (Modifiers::NONE, Key::ArrowDown),
            (Modifiers::CTRL, Key::N),
            (Modifiers::CTRL, Key::P),
        ] {
            input.consume_key(modifiers, key);
        }
    });
}

/// Lists the columns found under the prompt shown at `bar`, as many as `area` has room for around the selected one.
fn paint_matches(finder: &ColumnFinder, ui: &Ui, area: Rect, bar: Rect) {
    let layer = LayerId::new(Order::Foreground, Id::unique("finder matches"));
    let painter = ui.ctx().layer_painter(layer);
    let matches = finder.matches();
    let room = ((area.bottom() - bar.bottom()) / ROW).floor().max(1.0) as usize;
    let rows = matches.len().clamp(1, room.min(MOST_ROWS));
    let list = Rect::from_min_size(bar.left_bottom(), vec2(bar.width(), rows as f32 * ROW));
    painter.rect_filled(list, 0.0, BACKGROUND);
    let font = FontId::proportional(FONT_SIZE);
    let row = |line: usize| {
        let top = list.top() + line as f32 * ROW;
        Rect::from_min_size(pos2(list.left(), top), vec2(list.width(), ROW))
    };
    let Some(selected) = finder.selected() else {
        let at = row(0).left_center() + vec2(PADDING, 0.0);
        painter.text(at, Align2::LEFT_CENTER, "no such column", font, NUMBER);
        return;
    };
    let first = (selected + 1).saturating_sub(rows);
    for (line, (index, found)) in matches
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .enumerate()
    {
        let row = row(line);
        if index == selected {
            painter.rect_filled(row, 0.0, SELECTED);
        }
        painter.text(
            row.left_center() + vec2(PADDING, 0.0),
            Align2::LEFT_CENTER,
            found.number.to_string(),
            font.clone(),
            NUMBER,
        );
        let left = row.left() + PADDING + NUMBER_WIDTH;
        let mut job = LayoutJob::simple_singleline(found.name.clone(), font.clone(), TEXT);
        job.wrap = TextWrapping::truncate_at_width((row.right() - PADDING - left).max(0.0));
        let galley = painter.layout_job(job);
        let top = row.center().y - galley.size().y / 2.0;
        painter.galley(pos2(left, top), galley, TEXT);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, RawInput};
    use omotty_core::app::column_finder::Candidate;
    use omotty_core::domain::pane_id::PaneIds;
    use omotty_core::domain::strip_keys::Chord;

    use super::*;

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn text(typed: &str) -> Event {
        Event::Text(typed.to_owned())
    }

    fn input(events: Vec<Event>) -> RawInput {
        RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
            ..RawInput::default()
        }
    }

    /// What a finder over no columns comes to when `frames` of input follow the frame it opens in.
    fn after(frames: Vec<Vec<Event>>) -> (String, Option<PromptAction>) {
        over([Vec::new()].into_iter().chain(frames).collect())
    }

    /// What a finder over no columns comes to over `frames` of input, in the first of which it opens.
    fn over(frames: Vec<Vec<Event>>) -> (String, Option<PromptAction>) {
        let ctx = egui::Context::default();
        let mut view = FinderView::default();
        let mut finder = ColumnFinder::over(Vec::new());
        let mut action = None;
        for events in frames {
            let mut output = ctx.run_ui(input(events), |ui| action = view.show(&mut finder, ui));
            output.textures_delta.clear();
        }
        (finder.typed().to_owned(), action)
    }

    #[test]
    fn what_is_typed_before_it_is_first_painted_counts() {
        for (events, came_to) in [
            (vec![text("a"), text("b")], ("ab", None)),
            (
                vec![text("a"), text("b"), key(Key::Enter)],
                ("ab", Some(PromptAction::Submit)),
            ),
            (vec![key(Key::Escape)], ("", Some(PromptAction::Dismiss))),
        ] {
            let (typed, action) = over(vec![events]);
            assert_eq!((typed.as_str(), action), came_to);
        }
    }

    #[test]
    fn typing_goes_on_after_the_frame_it_is_first_painted_in() {
        let frames = vec![vec![text("a")], vec![text("b")], vec![key(Key::Enter)]];
        assert_eq!(over(frames), ("ab".to_owned(), Some(PromptAction::Submit)));
    }

    #[test]
    fn a_press_beside_it_leaves_it() {
        let beside = pos2(5.0, 590.0);
        let button = |pressed| Event::PointerButton {
            pos: beside,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let click = vec![Event::PointerMoved(beside), button(true), button(false)];
        assert_eq!(after(vec![click]).1, Some(PromptAction::Dismiss));
    }

    #[test]
    fn enter_submits_all_that_was_typed_before_it_in_the_same_frame() {
        assert_eq!(
            after(vec![vec![text("a"), text("b"), key(Key::Enter)]]),
            ("ab".to_owned(), Some(PromptAction::Submit))
        );
    }

    #[test]
    fn a_letter_an_arrow_and_enter_in_one_frame_pick_the_second_match() {
        let mut ids = PaneIds::default();
        let candidates: Vec<Candidate> = (1..)
            .zip(["zoo", "far", "fig"])
            .map(|(number, name)| Candidate {
                pane: ids.allocate(),
                number,
                name: name.to_owned(),
            })
            .collect();
        let fig = candidates[2].pane;
        let mut finder = ColumnFinder::over(candidates);
        let mut view = FinderView::default();
        let ctx = egui::Context::default();
        let mut frame = |finder: &mut ColumnFinder, events| {
            let mut action = None;
            let mut output = ctx.run_ui(input(events), |ui| action = view.show(finder, ui));
            output.textures_delta.clear();
            action
        };
        frame(&mut finder, Vec::new());
        for name in ["f", "down", "enter"] {
            finder.key(Chord::new(Default::default(), name));
        }
        let events = vec![text("f"), key(Key::ArrowDown), key(Key::Enter)];
        assert_eq!(frame(&mut finder, events), Some(PromptAction::Submit));
        assert_eq!(finder.picked(), Some(fig));
    }

    #[test]
    fn moving_the_selection_leaves_the_caret_where_it_is() {
        let typed = |events| after(vec![vec![text("ab")], events, vec![text("c")]]);
        for moves in [vec![key(Key::ArrowUp)], vec![key(Key::ArrowDown)]] {
            assert_eq!(typed(moves), ("abc".to_owned(), None));
        }
    }
}
