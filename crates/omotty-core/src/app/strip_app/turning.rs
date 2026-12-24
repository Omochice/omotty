//! Which way the strip runs, and going from one column to the next on it.

use super::{PaneOf, StripApp};
use crate::domain::axis::{Axis, Side, Step};
use crate::domain::strip::Strip;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::Terminals;

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// The axis the strip runs along, which the shape of the window decides unless the user wants it one way.
    pub fn axis(&self) -> Axis {
        self.settings.columns.axis(self.window_axis)
    }

    /// Notes the size of the window in pixels, which is taken to be a wide one until then.
    pub fn window_resized(&mut self, width: u32, height: u32) {
        self.window_axis = self.window_axis.in_window(width, height);
    }

    /// Has the columns `take` the step that leads to `side`, which tells whether there was one to take, or leaves them as they are when that lies across the strip.
    pub(super) fn step_towards(
        &mut self,
        side: Side,
        take: impl FnOnce(&mut Strip<PaneOf<T, P>>, Step) -> bool,
    ) {
        if let Some(step) = self.axis().step(side)
            && take(self.workspace.strip_mut(), step)
        {
            self.workspace.drop_down_mut().put_away();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::strip_app::rig::{
        ALT, ALT_SHIFT, App, app_with, app_with_drop_down, app_with_two_terminals, enter_copy_mode,
        in_copy_mode, pane_ids, press, shown_sessions,
    };
    use crate::domain::axis::Axis;
    use crate::domain::settings::Columns;
    use crate::domain::strip::Share;

    #[test]
    fn columns_the_user_wants_one_way_are_placed_so_from_the_start_and_in_every_window() {
        for (columns, axis) in [
            (Columns::SideBySide, Axis::Horizontal),
            (Columns::Stacked, Axis::Vertical),
        ] {
            let (mut app, _log) = app_with(&[]);
            app.settings.columns = columns;
            assert_eq!(app.axis(), axis, "{columns:?}");
            for (width, height) in [(1080, 1920), (1920, 1080), (0, 0)] {
                app.window_resized(width, height);
                assert_eq!(app.axis(), axis, "{columns:?} in {width} x {height}");
            }
        }
    }

    #[test]
    fn a_strip_runs_down_in_a_tall_window_and_to_the_right_in_any_other() {
        let (mut app, _log) = app_with(&[]);
        assert_eq!(app.axis(), Axis::Horizontal);
        for ((width, height), axis) in [
            ((1080, 1920), Axis::Vertical),
            ((0, 0), Axis::Vertical),
            ((1000, 1000), Axis::Horizontal),
        ] {
            app.window_resized(width, height);
            assert_eq!(app.axis(), axis, "{width} x {height}");
        }
    }

    #[test]
    fn a_strip_that_turns_keeps_its_columns_as_they_are() {
        let (mut app, _log) = app_with(&[1, 2, 3]);
        press(&mut app, ALT, "2");
        press(&mut app, ALT, "f");
        let columns = pane_ids(&app);
        app.window_resized(1080, 1920);
        assert_eq!(app.axis(), Axis::Vertical);
        assert_eq!(pane_ids(&app), columns);
        assert_eq!(app.strip().focused_index(), 2);
        assert_eq!(app.strip().columns()[2].share, Share::TwoThirds);
    }

    /// The size of a window, with the keys that lead back and forward along the strip in it.
    const ALONG: [((u32, u32), &str, &str); 2] =
        [((1920, 1080), "h", "l"), ((1080, 1920), "k", "j")];

    #[test]
    fn alt_with_h_j_k_and_l_goes_to_the_side_it_names() {
        for ((width, height), back, forward) in ALONG {
            let (mut app, _log) = app_with(&[1, 2]);
            app.window_resized(width, height);
            press(&mut app, ALT, back);
            assert_eq!(app.strip().focused_index(), 1, "{back}");
            press(&mut app, ALT, forward);
            assert_eq!(app.strip().focused_index(), 2, "{forward}");
        }
    }

    #[test]
    fn adding_shift_moves_the_column_to_that_side() {
        for ((width, height), back, forward) in ALONG {
            let (mut app, _log, _pages) = app_with_two_terminals();
            app.window_resized(width, height);
            press(&mut app, ALT_SHIFT, back);
            assert_eq!(shown_sessions(&app), [Some(5), Some(4)], "{back}");
            press(&mut app, ALT_SHIFT, forward);
            assert_eq!(shown_sessions(&app), [Some(4), Some(5)], "{forward}");
        }
    }

    /// The size of a window, with the keys for the sides across the strip in it.
    const ACROSS: [((u32, u32), [&str; 2]); 2] =
        [((1920, 1080), ["j", "k"]), ((1080, 1920), ["h", "l"])];

    /// Presses `keys` with Alt, without Shift and with it, in a window of this size.
    fn press_in(app: &mut App, (width, height): (u32, u32), keys: [&str; 2]) {
        app.window_resized(width, height);
        for key in keys {
            press(app, ALT, key);
            press(app, ALT_SHIFT, key);
        }
    }

    #[test]
    fn a_side_across_the_strip_leaves_the_terminal_over_the_columns_in_sight() {
        for (window, keys) in ACROSS {
            let (mut app, log) = app_with_drop_down();
            press_in(&mut app, window, keys);
            assert!(app.drop_down().is_some(), "{keys:?}");
            assert_eq!(log.borrow().keys, vec![], "{keys:?}");
        }
    }

    #[test]
    fn a_side_across_the_strip_leaves_copy_mode_on() {
        for (window, keys) in ACROSS {
            let (mut app, log) = app_with(&[]);
            enter_copy_mode(&mut app, &log);
            press_in(&mut app, window, keys);
            assert_eq!(in_copy_mode(&app), 1, "{keys:?}");
            assert_eq!(log.borrow().keys, vec![], "{keys:?}");
        }
    }

    #[test]
    fn a_side_across_the_strip_leaves_the_focus_and_the_column_to_go_back_to() {
        for (window, keys) in ACROSS {
            let (mut app, _log) = app_with(&[1, 2, 3]);
            press(&mut app, ALT, "1");
            press(&mut app, ALT, "2");
            press_in(&mut app, window, keys);
            assert_eq!(app.strip().focused_index(), 2, "{keys:?}");
            press(&mut app, ALT, "a");
            assert_eq!(app.strip().focused_index(), 1, "{keys:?}");
        }
    }
}
