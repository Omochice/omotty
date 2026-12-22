//! Which columns a window starts with, given what earlier windows left behind.

use std::collections::HashSet;

use crate::domain::parked_sessions::{ListedSession, sessions_to_reattach};
use crate::domain::strip::{Column, Strip, Width};
use crate::port::strip_store::{Recalled, SavedPane};

/// The columns to start with: those of the strips recalled, as they were, and right of them the sessions an earlier window left behind without a place.
///
/// `sessions` is everything the daemon has, or `None` when it could not be asked.
/// The strip always has the dashboard, and nothing else when nothing is left to come back to.
pub fn columns(recalled: Recalled, sessions: Option<Vec<ListedSession>>) -> Strip<SavedPane> {
    let elsewhere: HashSet<u128> = recalled.elsewhere.into_iter().collect();
    let parked: Option<Vec<u128>> = sessions.map(sessions_to_reattach);
    let mut shown = HashSet::new();
    // Asked for in strip order, so that a session named twice comes back where it is named first.
    let mut comes_back = |session: u128| {
        // Without an answer from the daemon each is worth a try, as the terminal then tells what became of it.
        let there = parked.as_ref().is_none_or(|ids| ids.contains(&session));
        there && !elsewhere.contains(&session) && shown.insert(session)
    };
    let mut columns: Vec<Column<SavedPane>> = Vec::new();
    let mut focused = None;
    for (nth, strip) in recalled.strips.into_iter().enumerate() {
        for (index, column) in strip.columns.into_iter().enumerate() {
            let wanted = match &column.item {
                SavedPane::Dashboard => !has_dashboard(&columns),
                SavedPane::Terminal(terminal) => comes_back(terminal.session),
                SavedPane::Page(_) => true,
            };
            if !wanted {
                continue;
            }
            columns.push(column);
            // The nearest one left of it when the focused column itself does not come back.
            if nth == 0 && (index <= strip.focused || focused.is_none()) {
                focused = Some(columns.len() - 1);
            }
        }
    }
    if !has_dashboard(&columns) {
        columns.insert(0, half(SavedPane::Dashboard));
        focused = focused.map(|focused| focused + 1);
    }
    for session in parked.iter().flatten().copied() {
        if comes_back(session) {
            columns.push(half(SavedPane::attached_to(session)));
        }
    }
    let focused = focused.unwrap_or(columns.len() - 1);
    Strip::of(columns, focused)
}

fn has_dashboard(columns: &[Column<SavedPane>]) -> bool {
    columns
        .iter()
        .any(|column| column.item == SavedPane::Dashboard)
}

fn half(item: SavedPane) -> Column<SavedPane> {
    Column {
        item,
        width: Width::Half,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::parked_sessions::SESSION_TAG;
    use crate::port::pages::Url;
    use crate::port::strip_store::SavedStrip;

    fn listed(id: u128) -> ListedSession {
        ListedSession {
            id,
            sequence: id as u64,
            tags: vec![SESSION_TAG.to_owned()],
            attached: false,
            exited: false,
        }
    }

    fn parked(ids: &[u128]) -> Option<Vec<ListedSession>> {
        Some(ids.iter().copied().map(listed).collect())
    }

    fn page(address: &str) -> SavedPane {
        SavedPane::Page(Url::parse(address).unwrap())
    }

    fn terminal(session: u128) -> SavedPane {
        SavedPane::attached_to(session)
    }

    fn strip(items: Vec<SavedPane>, focused: usize) -> SavedStrip {
        SavedStrip {
            columns: items.into_iter().map(half).collect(),
            focused,
            closing: Vec::new(),
        }
    }

    fn recalled(strips: Vec<SavedStrip>) -> Recalled {
        Recalled {
            strips,
            ..Recalled::default()
        }
    }

    fn items(strip: &Strip<SavedPane>) -> Vec<SavedPane> {
        strip.items().cloned().collect()
    }

    #[test]
    fn with_nothing_saved_the_sessions_left_behind_stand_right_of_the_dashboard() {
        let columns = columns(Recalled::default(), parked(&[1, 2]));
        assert_eq!(
            items(&columns),
            [SavedPane::Dashboard, terminal(1), terminal(2)]
        );
        assert_eq!(columns.focused_index(), 2);
    }

    #[test]
    fn with_nothing_left_there_is_only_the_dashboard() {
        for sessions in [parked(&[]), None] {
            let columns = columns(Recalled::default(), sessions);
            assert_eq!(items(&columns), [SavedPane::Dashboard]);
        }
    }

    #[test]
    fn columns_come_back_in_their_order_with_their_width_and_the_focus() {
        let mut saved = strip(
            vec![
                terminal(2),
                SavedPane::Dashboard,
                page("https://a.test/"),
                terminal(1),
            ],
            2,
        );
        saved.columns[1].width = Width::OneThird;
        saved.columns[3].width = Width::Full;
        let columns = columns(recalled(vec![saved.clone()]), parked(&[1, 2]));
        assert_eq!(columns.columns(), saved.columns);
        assert_eq!(columns.focused_index(), 2);
    }

    #[test]
    fn a_session_without_a_place_comes_last_and_does_not_take_the_focus() {
        let saved = strip(vec![SavedPane::Dashboard, terminal(2)], 1);
        let columns = columns(recalled(vec![saved]), parked(&[1, 2]));
        assert_eq!(
            items(&columns),
            [SavedPane::Dashboard, terminal(2), terminal(1)]
        );
        assert_eq!(columns.focused_index(), 1);
    }

    #[test]
    fn a_session_that_ended_or_is_shown_elsewhere_leaves_its_place() {
        let attached = ListedSession {
            attached: true,
            ..listed(1)
        };
        let exited = ListedSession {
            exited: true,
            ..listed(2)
        };
        let saved = strip(
            vec![
                SavedPane::Dashboard,
                terminal(1),
                terminal(2),
                terminal(3),
                terminal(4),
                terminal(5),
            ],
            4,
        );
        let recalled = Recalled {
            strips: vec![saved],
            elsewhere: vec![4],
            problems: Vec::new(),
        };
        let sessions = vec![attached, exited, listed(4), listed(5)];
        let columns = columns(recalled, Some(sessions));
        assert_eq!(items(&columns), [SavedPane::Dashboard, terminal(5)]);
        assert_eq!(columns.focused_index(), 0);
    }

    #[test]
    fn when_the_first_columns_are_gone_the_focus_is_on_the_first_left() {
        let saved = strip(vec![terminal(1), page("https://a.test/")], 0);
        let columns = columns(recalled(vec![saved]), parked(&[]));
        assert_eq!(
            items(&columns),
            [SavedPane::Dashboard, page("https://a.test/")]
        );
        assert_eq!(columns.focused_index(), 1);
    }

    #[test]
    fn a_session_another_window_is_about_to_end_does_not_come_back() {
        let recalled = Recalled {
            elsewhere: vec![1],
            ..Recalled::default()
        };
        let columns = columns(recalled, parked(&[1]));
        assert_eq!(items(&columns), [SavedPane::Dashboard]);
    }

    #[test]
    fn while_the_daemon_does_not_answer_every_saved_session_is_tried() {
        let saved = strip(vec![SavedPane::Dashboard, terminal(1), terminal(2)], 2);
        let recalled = Recalled {
            strips: vec![saved],
            elsewhere: vec![1],
            problems: Vec::new(),
        };
        let columns = columns(recalled, None);
        assert_eq!(items(&columns), [SavedPane::Dashboard, terminal(2)]);
    }

    #[test]
    fn the_strips_of_several_windows_become_one_with_one_dashboard() {
        let first = strip(vec![SavedPane::Dashboard, terminal(1)], 0);
        let second = strip(
            vec![SavedPane::Dashboard, terminal(1), page("https://a.test/")],
            2,
        );
        let columns = columns(recalled(vec![first, second]), parked(&[1]));
        assert_eq!(
            items(&columns),
            [SavedPane::Dashboard, terminal(1), page("https://a.test/")]
        );
        assert_eq!(columns.focused_index(), 0);
    }
}
