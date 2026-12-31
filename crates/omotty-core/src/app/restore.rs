//! Which columns a window starts with, given what earlier windows left behind.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::domain::parked_sessions::{ListedSession, sessions_to_reattach};
use crate::domain::strip::{Column, Share, Strip};
use crate::port::pages::Url;
use crate::port::strip_store::{Recalled, SavedPage, SavedPane, SavedTerminal};

/// What a column of a window that starts is opened with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opening {
    /// The dashboard.
    Dashboard,
    /// The session of a terminal, which tells what became of it when it is gone.
    Session(SavedTerminal),
    /// A new shell in a directory, as far as one is known, in place of one that is gone.
    Shell(Option<PathBuf>),
    /// A command whose session is gone, for the user to run again.
    Offer(SavedTerminal),
    /// A page.
    Page(PageAgain),
}

/// A page to open again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageAgain {
    /// The address it was at.
    pub url: Url,
    /// Whether it is loaded only once the user asks for it.
    pub held_back: bool,
}

/// What a window starts with.
#[derive(Debug, Clone)]
pub struct Beginning {
    /// The columns, always with the dashboard among them.
    pub columns: Strip<Opening>,
    /// The terminal over the columns, which is out of sight at first.
    pub drop_down: Option<SavedTerminal>,
}

/// What becomes of a session a strip names.
enum Fate {
    ComesBack,
    /// The daemon has never heard of it, as after a restart.
    Gone,
    /// It ended, or it is for another window to show.
    LeftOut,
}

/// What to start with: the columns of the strips recalled, as they were, and after them the sessions an earlier window left behind without a place.
///
/// `sessions` is everything the daemon has, or `None` when it could not be asked.
/// A page that had not settled may be what an earlier window ended of, and is held back for the user to decide on.
/// A shell the daemon no longer has is replaced by a new one in the same directory, while a command is left for the user to run again.
/// There is nothing but the dashboard when nothing is left to come back to.
pub fn beginning(recalled: Recalled, sessions: Option<Vec<ListedSession>>) -> Beginning {
    let elsewhere: HashSet<u128> = recalled.elsewhere.into_iter().collect();
    let known: Option<HashSet<u128>> = sessions
        .as_ref()
        .map(|sessions| sessions.iter().map(|session| session.id).collect());
    let parked: Vec<u128> = sessions.map(sessions_to_reattach).unwrap_or_default();
    let mut shown = HashSet::new();
    // Asked for in strip order, so that a session named twice comes back where it is named first.
    let mut fate = |session: u128| {
        if elsewhere.contains(&session) || !shown.insert(session) {
            return Fate::LeftOut;
        }
        match &known {
            // Without an answer from the daemon each is worth a try, as the terminal then tells what became of it.
            None => Fate::ComesBack,
            Some(known) if !known.contains(&session) => Fate::Gone,
            Some(_) if parked.contains(&session) => Fate::ComesBack,
            Some(_) => Fate::LeftOut,
        }
    };
    let mut columns: Vec<Column<Opening>> = Vec::new();
    let mut focused = None;
    let mut over = Vec::new();
    let mut closing: HashMap<u128, SavedTerminal> = HashMap::new();
    for (nth, strip) in recalled.strips.into_iter().enumerate() {
        for (index, Column { item, share }) in strip.columns.into_iter().enumerate() {
            let item = match item {
                SavedPane::Dashboard if has_dashboard(&columns) => continue,
                SavedPane::Dashboard => Opening::Dashboard,
                SavedPane::Terminal(terminal) => match fate(terminal.session) {
                    Fate::LeftOut => continue,
                    Fate::Gone if terminal.command.is_none() => Opening::Shell(terminal.directory),
                    Fate::Gone => Opening::Offer(terminal),
                    Fate::ComesBack => Opening::Session(terminal),
                },
                SavedPane::Page(SavedPage { url, settled }) => Opening::Page(PageAgain {
                    url,
                    held_back: !settled,
                }),
            };
            columns.push(Column { item, share });
            // The nearest one before it when the focused column itself does not come back.
            if nth == 0 && (index <= strip.focused || focused.is_none()) {
                focused = Some(columns.len() - 1);
            }
        }
        // One that is gone is left to be opened anew where the user is by then.
        over.extend(
            strip
                .drop_down
                .filter(|terminal| matches!(fate(terminal.session), Fate::ComesBack)),
        );
        let closed = strip.closing.into_iter();
        closing.extend(closed.map(|terminal| (terminal.session, terminal)));
    }
    if !has_dashboard(&columns) {
        columns.insert(0, half(Opening::Dashboard));
        focused = focused.map(|focused| focused + 1);
    }
    let mut over = over.into_iter();
    let drop_down = over.next();
    // There is one place over the columns, and the shells of the other windows are not to be lost.
    columns.extend(over.map(|terminal| half(Opening::Session(terminal))));
    for &session in &parked {
        if let Fate::ComesBack = fate(session) {
            let terminal = closing.remove(&session);
            let terminal = terminal.unwrap_or_else(|| SavedTerminal::of(session));
            columns.push(half(Opening::Session(terminal)));
        }
    }
    let focused = focused.unwrap_or(columns.len() - 1);
    Beginning {
        columns: Strip::of(columns, focused),
        drop_down,
    }
}

fn has_dashboard(columns: &[Column<Opening>]) -> bool {
    columns
        .iter()
        .any(|column| column.item == Opening::Dashboard)
}

fn half<T>(item: T) -> Column<T> {
    Column {
        item,
        share: Share::Half,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::parked_sessions::SESSION_TAG;
    use crate::port::strip_store::SavedStrip;
    use crate::port::terminals::Command;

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
        SavedPane::Page(SavedPage {
            url: Url::parse(address).unwrap(),
            settled: true,
        })
    }

    fn terminal(session: u128) -> SavedPane {
        SavedPane::attached_to(session)
    }

    fn strip(items: Vec<SavedPane>, focused: usize) -> SavedStrip {
        SavedStrip {
            columns: items.into_iter().map(half).collect(),
            focused,
            ..SavedStrip::default()
        }
    }

    fn recalled(strips: Vec<SavedStrip>) -> Recalled {
        Recalled {
            strips,
            ..Recalled::default()
        }
    }

    fn columns(recalled: Recalled, sessions: Option<Vec<ListedSession>>) -> Strip<Opening> {
        beginning(recalled, sessions).columns
    }

    /// A strip of the dashboard alone, with the terminal showing `session` over it.
    fn under(session: u128) -> SavedStrip {
        SavedStrip {
            drop_down: Some(SavedTerminal::of(session)),
            ..strip(vec![SavedPane::Dashboard], 0)
        }
    }

    /// What `strip` opens, with every column that shows again what it did as it was saved.
    fn items(strip: &Strip<Opening>) -> Vec<SavedPane> {
        let saved = |item: &Opening| match item.clone() {
            Opening::Dashboard => SavedPane::Dashboard,
            Opening::Session(terminal) => SavedPane::Terminal(terminal),
            Opening::Page(PageAgain { url, held_back }) => SavedPane::Page(SavedPage {
                url,
                settled: !held_back,
            }),
            Opening::Shell(_) | Opening::Offer(_) => panic!("{item:?} does not"),
        };
        strip.items().map(saved).collect()
    }

    #[test]
    fn with_nothing_saved_the_sessions_left_behind_stand_after_the_dashboard() {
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
    fn columns_come_back_in_their_order_with_their_share_and_the_focus() {
        let mut saved = strip(
            vec![
                terminal(2),
                SavedPane::Dashboard,
                page("https://a.test/"),
                terminal(1),
            ],
            2,
        );
        saved.columns[1].share = Share::OneThird;
        saved.columns[3].share = Share::Full;
        let columns = columns(recalled(vec![saved.clone()]), parked(&[1, 2]));
        assert_eq!(
            items(&columns),
            saved
                .columns
                .iter()
                .map(|column| column.item.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            columns
                .columns()
                .iter()
                .map(|column| column.share)
                .collect::<Vec<_>>(),
            [Share::Half, Share::OneThird, Share::Half, Share::Full]
        );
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
                terminal(4),
                terminal(5),
            ],
            3,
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
        let recalled = Recalled {
            elsewhere: vec![1],
            ..recalled(vec![saved])
        };
        let columns = columns(recalled, parked(&[]));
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
    fn a_shell_the_daemon_lost_is_replaced_in_its_place_and_a_command_is_left_to_be_offered() {
        let shell = |session, directory: Option<&str>| {
            SavedPane::Terminal(SavedTerminal {
                directory: directory.map(PathBuf::from),
                ..SavedTerminal::of(session)
            })
        };
        let command = SavedTerminal {
            command: Some(Command {
                program: "claude".to_owned(),
                args: Vec::new(),
            }),
            ..SavedTerminal::of(3)
        };
        let saved = strip(
            vec![
                shell(1, Some("/srv")),
                SavedPane::Dashboard,
                shell(2, None),
                SavedPane::Terminal(command.clone()),
            ],
            2,
        );
        let columns = columns(recalled(vec![saved]), parked(&[4]));
        assert_eq!(
            columns.items().cloned().collect::<Vec<_>>(),
            [
                Opening::Shell(Some(PathBuf::from("/srv"))),
                Opening::Dashboard,
                Opening::Shell(None),
                Opening::Offer(command),
                Opening::Session(SavedTerminal::of(4)),
            ]
        );
        assert_eq!(columns.focused_index(), 2);
    }

    #[test]
    fn a_terminal_a_window_was_about_to_end_comes_back_last_as_it_was() {
        let command = SavedTerminal {
            command: Some(Command {
                program: "make".to_owned(),
                args: Vec::new(),
            }),
            directory: Some(PathBuf::from("/src")),
            ..SavedTerminal::of(2)
        };
        let saved = SavedStrip {
            closing: vec![SavedTerminal::of(3), command.clone()],
            ..strip(vec![SavedPane::Dashboard, terminal(1)], 1)
        };
        let columns = columns(recalled(vec![saved]), parked(&[1, 2]));
        assert_eq!(
            items(&columns),
            [
                SavedPane::Dashboard,
                terminal(1),
                SavedPane::Terminal(command)
            ]
        );
    }

    #[test]
    fn a_page_that_had_not_settled_is_held_back_in_its_place() {
        let url = Url::parse("https://a.test/").unwrap();
        let unsettled = SavedPane::Page(SavedPage {
            url: url.clone(),
            settled: false,
        });
        let saved = strip(vec![SavedPane::Dashboard, unsettled], 1);
        let columns = columns(recalled(vec![saved]), None);
        let held_back = Opening::Page(PageAgain {
            url,
            held_back: true,
        });
        assert_eq!(columns.focused(), Some(&held_back));
    }

    #[test]
    fn a_session_the_daemon_lost_is_for_the_window_that_still_shows_it() {
        let saved = strip(vec![SavedPane::Dashboard, terminal(1)], 1);
        let recalled = Recalled {
            elsewhere: vec![1],
            ..recalled(vec![saved])
        };
        let columns = columns(recalled, parked(&[]));
        assert_eq!(items(&columns), [SavedPane::Dashboard]);
    }

    #[test]
    fn the_terminal_over_the_columns_comes_back_over_them() {
        for sessions in [parked(&[1, 2]), None] {
            let known = sessions.is_some();
            let beginning = beginning(recalled(vec![under(2)]), sessions);
            assert_eq!(beginning.drop_down, Some(SavedTerminal::of(2)));
            let left = [SavedPane::Dashboard, terminal(1)];
            assert_eq!(items(&beginning.columns), left[..if known { 2 } else { 1 }]);
        }
    }

    #[test]
    fn a_terminal_over_the_columns_that_is_gone_or_shown_elsewhere_does_not_come_back() {
        let elsewhere = Recalled {
            elsewhere: vec![2],
            ..recalled(vec![under(2)])
        };
        for (recalled, sessions) in [
            (recalled(vec![under(2)]), parked(&[])),
            (elsewhere, parked(&[2])),
        ] {
            let beginning = beginning(recalled, sessions);
            assert_eq!(beginning.drop_down, None);
            assert_eq!(items(&beginning.columns), [SavedPane::Dashboard]);
        }
    }

    #[test]
    fn of_the_terminals_over_several_windows_the_first_stays_over_the_columns() {
        let beginning = beginning(recalled(vec![under(1), under(2)]), parked(&[1, 2]));
        assert_eq!(beginning.drop_down, Some(SavedTerminal::of(1)));
        assert_eq!(
            items(&beginning.columns),
            [SavedPane::Dashboard, terminal(2)]
        );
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
