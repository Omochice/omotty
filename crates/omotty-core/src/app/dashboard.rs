//! The dashboard's rows and selection, and the text a row is headed with.

use crate::app::workspace::RowContent;
use crate::domain::display_text::without_bidi_controls;
use crate::domain::pane_id::PaneId;
use crate::domain::program_status::{State, Summary};
use crate::domain::row_selection::RowSelection;
use crate::domain::strip_keys::{Chord, Modifiers};

/// One column of the strip as the dashboard lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Names the column the row stands for.
    pub key: PaneId,
    /// What the row shows.
    pub content: RowContent,
}

/// The rows of the dashboard, which one is selected, and why program status may be missing.
#[derive(Debug, Default)]
pub struct Dashboard {
    rows: Vec<Row>,
    selection: RowSelection,
    unavailable: Option<String>,
}

impl Dashboard {
    /// Replaces the rows, keeping the selection on the column it was on while that column is still listed.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let selected = self.selected().map(|index| self.rows[index].key);
        self.rows = rows;
        let moved_to = selected.and_then(|key| self.rows.iter().position(|row| row.key == key));
        if let Some(index) = moved_to {
            self.selection.select(index);
        }
    }

    /// Notes why program status no longer arrives.
    pub fn set_unavailable(&mut self, reason: String) {
        self.unavailable = Some(reason);
    }

    /// Moves the selection on `j` and `k`, and on `enter` returns the column of the selected row.
    ///
    /// Any modifier leaves the key alone.
    pub fn key(&mut self, chord: Chord<'_>) -> Option<PaneId> {
        if chord.modifiers != Modifiers::default() {
            return None;
        }
        let len = self.rows.len();
        match chord.key {
            "j" => self.selection.down(len),
            "k" => self.selection.up(len),
            "enter" => return self.selection.index(len).map(|index| self.rows[index].key),
            _ => {}
        }
        None
    }

    /// The rows from top to bottom.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The position of the selected row, or `None` when there are no rows.
    pub fn selected(&self) -> Option<usize> {
        self.selection.index(self.rows.len())
    }

    /// Why program status no longer arrives, once it has stopped.
    pub fn unavailable(&self) -> Option<&str> {
        self.unavailable.as_deref()
    }
}

/// The headline of a terminal's row, from the status its program reported and the directory its shell is in.
pub fn terminal_headline(status: Option<&Summary>, directory: Option<&str>) -> String {
    let directory = directory.map(without_bidi_controls);
    let Some(summary) = status else {
        return directory.unwrap_or_else(|| "terminal".to_owned());
    };
    let mut parts = vec![state_name(summary.state).to_owned()];
    parts.extend(summary.app.clone());
    parts.extend(summary.title.as_deref().map(without_bidi_controls));
    parts.extend(directory);
    parts.join(" · ")
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Idle => "idle",
        State::Done => "done",
        State::Working => "working",
        State::Error => "error",
        State::Blocked => "blocked",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pane_id::PaneIds;

    fn blocked() -> Summary {
        Summary {
            state: State::Blocked,
            app: Some("claude".to_owned()),
            title: Some("permission".to_owned()),
            msg: None,
        }
    }

    #[test]
    fn a_terminal_without_status_is_named_by_its_directory() {
        assert_eq!(terminal_headline(None, Some("~/src")), "~/src");
    }

    #[test]
    fn a_terminal_with_status_shows_its_directory_after_the_status() {
        assert_eq!(
            terminal_headline(Some(&blocked()), Some("~/src")),
            "blocked · claude · permission · ~/src"
        );
    }

    #[test]
    fn a_terminal_without_a_directory_keeps_its_headline() {
        assert_eq!(terminal_headline(None, None), "terminal");
        assert_eq!(
            terminal_headline(Some(&blocked()), None),
            "blocked · claude · permission"
        );
    }

    fn plain(key: &str) -> Chord<'_> {
        Chord {
            modifiers: Modifiers::default(),
            key,
        }
    }

    fn rows_of(keys: &[PaneId]) -> Vec<Row> {
        keys.iter()
            .map(|&key| Row {
                key,
                content: RowContent::Terminal {
                    status: None,
                    directory: None,
                },
            })
            .collect()
    }

    fn dashboard_of(keys: &[PaneId]) -> Dashboard {
        let mut dashboard = Dashboard::default();
        dashboard.set_rows(rows_of(keys));
        dashboard
    }

    #[test]
    fn enter_picks_the_column_of_the_row_j_and_k_select() {
        let mut ids = PaneIds::default();
        let keys = [ids.allocate(), ids.allocate(), ids.allocate()];
        let mut dashboard = dashboard_of(&keys);
        assert_eq!(dashboard.key(plain("j")), None);
        assert_eq!(dashboard.key(plain("j")), None);
        assert_eq!(dashboard.key(plain("k")), None);
        assert_eq!(dashboard.key(plain("enter")), Some(keys[1]));
    }

    #[test]
    fn the_selection_stays_on_its_terminal_when_the_rows_change() {
        let mut ids = PaneIds::default();
        let [first, second, third, opened] = std::array::from_fn(|_| ids.allocate());
        let mut dashboard = dashboard_of(&[first, second, third]);
        dashboard.key(plain("j"));
        dashboard.set_rows(rows_of(&[opened, first, second, third]));
        assert_eq!(dashboard.selected(), Some(2));
        assert_eq!(dashboard.key(plain("enter")), Some(second));
    }

    #[test]
    fn the_selection_keeps_its_place_when_its_terminal_is_gone() {
        let mut ids = PaneIds::default();
        let [first, second, third] = std::array::from_fn(|_| ids.allocate());
        let mut dashboard = dashboard_of(&[first, second, third]);
        dashboard.key(plain("j"));
        dashboard.set_rows(rows_of(&[first, third]));
        assert_eq!(dashboard.key(plain("enter")), Some(third));
    }

    #[test]
    fn a_modified_key_or_an_empty_list_picks_nothing() {
        let mut ids = PaneIds::default();
        let mut dashboard = dashboard_of(&[ids.allocate()]);
        let shifted = Chord {
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            key: "enter",
        };
        assert_eq!(dashboard.key(shifted), None);
        assert_eq!(Dashboard::default().key(plain("enter")), None);
    }
}
