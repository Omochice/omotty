//! The dashboard's rows and selection, and the text a row is headed with.

use crate::app::workspace::RowContent;
use crate::domain::display_text::without_bidi_controls;
use crate::domain::pane_id::PaneId;
use crate::domain::program_status::{Kind, State, Summary};
use crate::domain::row_selection::RowSelection;
use crate::domain::strip_keys::{Chord, Modifiers};

/// One terminal as the dashboard lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Names the terminal the row stands for.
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
    /// Replaces the rows, listing the terminals that wait on the user first and otherwise keeping the order given.
    ///
    /// The selection stays on the terminal it was on while that is still listed.
    pub fn set_rows(&mut self, mut rows: Vec<Row>) {
        rows.sort_by_key(|row| place(&row.content));
        let selected = self.selected().map(|index| self.rows[index].key);
        self.rows = rows;
        let moved_to = selected.and_then(|key| self.rows.iter().position(|row| row.key == key));
        if let Some(index) = moved_to {
            self.selection.select(index);
        }
    }

    /// Notes why program status does not arrive, or that it does.
    pub fn set_unavailable(&mut self, reason: Option<String>) {
        self.unavailable = reason;
    }

    /// Moves the selection on `j` and `k`, and on `enter` returns the terminal of the selected row.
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

    /// Selects the row of the terminal named `key`, as long as it is still listed.
    pub fn select(&mut self, key: PaneId) {
        if let Some(index) = self.rows.iter().position(|row| row.key == key) {
            self.selection.select(index);
        }
    }

    /// The rows from top to bottom.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The position of the selected row, or `None` when there are no rows.
    pub fn selected(&self) -> Option<usize> {
        self.selection.index(self.rows.len())
    }

    /// Why program status does not arrive, while it does not.
    pub fn unavailable(&self) -> Option<&str> {
        self.unavailable.as_deref()
    }
}

/// Where a row goes among the others, the lowest first.
fn place(content: &RowContent) -> u8 {
    let RowContent::Terminal { status, .. } = content;
    // A finished terminal comes before a working one, although `State` orders the two the other way.
    // That order picks the one record a session is shown with, where work still under way says more than a part that finished.
    // Among sessions, the one with a result to read is the one to open next.
    match status.as_ref().map(|status| status.state) {
        Some(State::Blocked) => 0,
        Some(State::Error) => 1,
        Some(State::Done) => 2,
        Some(State::Working) => 3,
        Some(State::Idle) => 4,
        None => 5,
    }
}

/// The headline of a row that shows `content`.
pub fn row_headline(content: &RowContent) -> String {
    let RowContent::Terminal {
        status,
        directory,
        over_columns,
    } = content;
    let headline = terminal_headline(status.as_ref(), directory.as_deref());
    // Said first, because what does not fit on the row is cut off at its end.
    if *over_columns {
        format!("drop-down · {headline}")
    } else {
        headline
    }
}

/// What a terminal is called by, from the status its program reported and the directory its shell is in.
pub fn terminal_headline(status: Option<&Summary>, directory: Option<&str>) -> String {
    let directory = directory.map(without_bidi_controls);
    let Some(summary) = status else {
        return directory.unwrap_or_else(|| "terminal".to_owned());
    };
    let mut state = state_name(summary.state).to_owned();
    if let Some(kind) = summary.kind {
        state = format!("{state}: {}", kind_name(kind));
    }
    if let Some(progress) = summary.progress {
        state = format!("{state} {progress}%");
    }
    let mut parts = vec![state];
    parts.extend(summary.app.clone());
    parts.extend(summary.title.as_deref().map(without_bidi_controls));
    parts.extend(directory);
    parts.join(" · ")
}

/// The share of the work a terminal's program reported as done, from 0 to 1, or `None` when it reported none.
pub fn terminal_progress(status: Option<&Summary>) -> Option<f32> {
    status?.progress.map(|progress| f32::from(progress) / 100.0)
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

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Permission => "permission",
        Kind::Question => "question",
        Kind::Auth => "auth",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pane_id::PaneIds;

    fn blocked() -> Summary {
        Summary {
            state: State::Blocked,
            kind: None,
            progress: None,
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
    fn the_row_of_the_terminal_over_the_columns_says_so() {
        for (over_columns, headline) in [(false, "~/src"), (true, "drop-down · ~/src")] {
            let content = RowContent::Terminal {
                status: None,
                directory: Some("~/src".to_owned()),
                over_columns,
            };
            assert_eq!(row_headline(&content), headline);
        }
    }

    #[test]
    fn a_terminal_without_a_directory_keeps_its_headline() {
        assert_eq!(terminal_headline(None, None), "terminal");
        assert_eq!(
            terminal_headline(Some(&blocked()), None),
            "blocked · claude · permission"
        );
    }

    #[test]
    fn a_blocked_terminal_names_what_it_waits_for_beside_its_state() {
        for (kind, headline) in [
            (Kind::Permission, "blocked: permission · claude · deploy"),
            (Kind::Question, "blocked: question · claude · deploy"),
            (Kind::Auth, "blocked: auth · claude · deploy"),
        ] {
            let summary = Summary {
                kind: Some(kind),
                title: Some("deploy".to_owned()),
                ..blocked()
            };
            assert_eq!(terminal_headline(Some(&summary), None), headline);
        }
    }

    fn working_at(progress: Option<u8>) -> Summary {
        Summary {
            state: State::Working,
            progress,
            title: Some("deploy".to_owned()),
            ..blocked()
        }
    }

    #[test]
    fn a_working_terminal_says_how_far_it_is_beside_its_state() {
        assert_eq!(
            terminal_headline(Some(&working_at(Some(40))), None),
            "working 40% · claude · deploy"
        );
        assert_eq!(
            terminal_headline(Some(&working_at(None)), None),
            "working · claude · deploy"
        );
    }

    #[test]
    fn the_progress_bar_covers_the_part_of_the_work_that_is_over() {
        for (progress, fraction) in [(0, 0.0), (40, 0.4), (100, 1.0)] {
            let summary = working_at(Some(progress));
            assert_eq!(terminal_progress(Some(&summary)), Some(fraction));
        }
    }

    #[test]
    fn a_terminal_that_reports_no_progress_has_no_bar() {
        assert_eq!(terminal_progress(Some(&working_at(None))), None);
        assert_eq!(terminal_progress(None), None);
    }

    fn plain(key: &str) -> Chord<'_> {
        Chord {
            modifiers: Modifiers::default(),
            key,
        }
    }

    fn row_in(key: PaneId, state: Option<State>) -> Row {
        Row {
            key,
            content: RowContent::Terminal {
                status: state.map(|state| Summary {
                    state,
                    kind: None,
                    progress: None,
                    app: None,
                    title: None,
                    msg: None,
                }),
                directory: None,
                over_columns: false,
            },
        }
    }

    fn keys_of(dashboard: &Dashboard) -> Vec<PaneId> {
        dashboard.rows().iter().map(|row| row.key).collect()
    }

    #[test]
    fn terminals_that_wait_on_the_user_are_listed_first() {
        let mut ids = PaneIds::default();
        let [silent, idle, working, done, error, blocked] = std::array::from_fn(|_| ids.allocate());
        let mut dashboard = Dashboard::default();
        dashboard.set_rows(vec![
            row_in(silent, None),
            row_in(idle, Some(State::Idle)),
            row_in(working, Some(State::Working)),
            row_in(done, Some(State::Done)),
            row_in(error, Some(State::Error)),
            row_in(blocked, Some(State::Blocked)),
        ]);
        assert_eq!(
            keys_of(&dashboard),
            vec![blocked, error, done, working, idle, silent]
        );
    }

    #[test]
    fn terminals_in_the_same_state_keep_the_order_of_their_columns() {
        let mut ids = PaneIds::default();
        let [first, second, third] = std::array::from_fn(|_| ids.allocate());
        let mut dashboard = Dashboard::default();
        dashboard.set_rows(vec![
            row_in(first, Some(State::Working)),
            row_in(second, Some(State::Blocked)),
            row_in(third, Some(State::Working)),
        ]);
        assert_eq!(keys_of(&dashboard), vec![second, first, third]);
    }

    #[test]
    fn the_selection_follows_a_terminal_whose_state_moves_its_row() {
        let mut ids = PaneIds::default();
        let [first, second] = std::array::from_fn(|_| ids.allocate());
        let mut dashboard = dashboard_of(&[first, second]);
        dashboard.set_rows(vec![
            row_in(first, None),
            row_in(second, Some(State::Blocked)),
        ]);
        assert_eq!(keys_of(&dashboard), vec![second, first]);
        assert_eq!(dashboard.key(plain("enter")), Some(first));
    }

    fn rows_of(keys: &[PaneId]) -> Vec<Row> {
        keys.iter()
            .map(|&key| Row {
                key,
                content: RowContent::Terminal {
                    status: None,
                    directory: None,
                    over_columns: false,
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
    fn a_row_is_selected_by_its_terminal_unless_that_is_no_longer_listed() {
        let mut ids = PaneIds::default();
        let [first, second, closed] = std::array::from_fn(|_| ids.allocate());
        let mut dashboard = dashboard_of(&[first, second]);
        dashboard.select(second);
        assert_eq!(dashboard.selected(), Some(1));
        dashboard.select(closed);
        assert_eq!(dashboard.selected(), Some(1));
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
