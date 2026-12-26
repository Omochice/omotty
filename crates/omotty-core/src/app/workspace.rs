use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::app::drop_down::{DropDown, Slot};
use crate::domain::program_status::{Record, Reports, Summary};
use crate::domain::strip::Strip;
use crate::domain::working_dir::{self, CwdChange, Locality};

/// The window title while the focused pane has nothing better to offer.
pub const APP_TITLE: &str = "omotty";

/// What a workspace needs to know about one of its panes at the moment it asks.
///
/// Asked for on demand rather than stored, because a terminal learns its session only after the pane opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Facts {
    /// A terminal, with its session once the daemon has assigned one.
    Terminal { session: Option<u128> },
    /// A web page, with the title it gave itself once it has one.
    Page { title: Option<String> },
    /// The dashboard listing the other panes.
    Dashboard,
}

/// What one dashboard row describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowContent {
    /// A terminal, with the status its program reported and the directory its shell is in, as far as they are known, and whether it is the one over the columns.
    Terminal {
        status: Option<Summary>,
        directory: Option<String>,
        over_columns: bool,
    },
}

/// What closing the focused pane comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseRequest {
    /// The focused pane goes.
    Close,
    /// Nothing goes, because the focused pane is the dashboard and other panes remain.
    Keep,
    /// The app ends, because the focused pane is the dashboard and nothing else is left.
    Quit,
}

/// The panes of one workspace, in their strip and over it, with what their sessions reported.
///
/// Generic over the pane so the rules here hold without a window to draw in.
pub struct Workspace<P> {
    strip: Strip<P>,
    drop_down: DropDown<P>,
    statuses: HashMap<u128, Reports>,
    /// Whether what all sessions report was ever listed.
    statuses_listed: bool,
    directories: HashMap<u128, Directory>,
}

/// The directory a session reported.
struct Directory {
    label: String,
    /// Where it is on this machine, or nothing when it is on another host.
    local: Option<PathBuf>,
}

impl<P> Workspace<P> {
    /// Starts a workspace holding only `dashboard`.
    pub fn new(dashboard: P) -> Self {
        Self {
            strip: Strip::new(dashboard),
            drop_down: DropDown::default(),
            statuses: HashMap::new(),
            statuses_listed: false,
            directories: HashMap::new(),
        }
    }

    /// The panes in their columns.
    pub fn strip(&self) -> &Strip<P> {
        &self.strip
    }

    /// The panes in their columns, for rearranging them.
    pub fn strip_mut(&mut self) -> &mut Strip<P> {
        &mut self.strip
    }

    /// The panes over the columns.
    pub fn drop_down(&self) -> &DropDown<P> {
        &self.drop_down
    }

    /// The panes over the columns, for bringing them up and putting them away.
    pub fn drop_down_mut(&mut self) -> &mut DropDown<P> {
        &mut self.drop_down
    }

    /// The pane the keys go to: the one over the columns while it is in sight, and that of the focused column otherwise.
    pub fn focused(&self) -> Option<&P> {
        self.drop_down.shown().or_else(|| self.strip.focused())
    }

    /// The pane the keys go to, for handing it one.
    pub fn focused_mut(&mut self) -> Option<&mut P> {
        self.drop_down
            .shown_mut()
            .or_else(|| self.strip.focused_mut())
    }

    /// Every pane but the one the keys go to.
    pub fn unfocused_mut(&mut self) -> impl Iterator<Item = &mut P> {
        let covered = self.drop_down.shown_slot().is_some();
        let focused = (!covered).then_some(self.strip.focused_index());
        let columns = self.strip.items_mut().enumerate();
        let shown = self.drop_down.shown_slot();
        let over = self.drop_down.panes_mut();
        columns
            .filter_map(move |(index, pane)| (Some(index) != focused).then_some(pane))
            .chain(over.filter_map(move |(slot, pane)| (Some(slot) != shown).then_some(pane)))
    }

    /// Every pane, in sight or not.
    pub fn panes(&self) -> impl Iterator<Item = &P> {
        let over = self.drop_down.panes().map(|(_, pane)| pane);
        self.strip.items().chain(over)
    }

    /// Every pane, in sight or not, for changing them in place.
    pub fn panes_mut(&mut self) -> impl Iterator<Item = &mut P> {
        let over = self.drop_down.panes_mut().map(|(_, pane)| pane);
        self.strip.items_mut().chain(over)
    }

    /// Keeps `records` as everything `session` reports now, and returns the status it is shown with when that is news.
    pub fn record_status(&mut self, session: u128, records: Vec<Record>) -> Option<Summary> {
        self.statuses.entry(session).or_default().replace(records)
    }

    /// Keeps `held` as everything the sessions report, forgetting the sessions it leaves out, and returns those that report something else than when they were last heard of, each with its news as [`Self::record_status`] returns it.
    ///
    /// What the user has seen of them stays seen.
    /// The first time returns none, as nothing tells then what is new.
    pub fn hold_statuses(
        &mut self,
        held: Vec<(u128, Vec<Record>)>,
    ) -> Vec<(u128, Option<Summary>)> {
        let first = !std::mem::replace(&mut self.statuses_listed, true);
        let mut before = std::mem::take(&mut self.statuses);
        let mut changed = Vec::new();
        for (session, records) in held {
            let mut reports = before.remove(&session).unwrap_or_default();
            if first {
                reports.hold(records);
            } else if !reports.are(&records) {
                changed.push((session, reports.replace(records)));
            }
            self.statuses.insert(session, reports);
        }
        changed
    }

    /// Forgets everything `session` reported.
    pub fn forget_status(&mut self, session: u128) {
        self.statuses.remove(&session);
    }

    /// The status `session` is shown with, or `None` when it reported nothing that is still to be seen.
    pub fn status(&self, session: u128) -> Option<Summary> {
        self.statuses.get(&session)?.summary()
    }

    /// Notes that the user has looked at `session`, so that what it finished until now is no longer shown.
    pub fn see_status(&mut self, session: u128) {
        if let Some(reports) = self.statuses.get_mut(&session) {
            reports.see();
        }
    }

    /// Keeps the directory `change` reports, shortened against `here`, or forgets it when there is none to show.
    pub fn record_cwd(&mut self, change: CwdChange, here: &Locality) {
        let directory = change.cwd.and_then(|cwd| {
            Some(Directory {
                label: working_dir::label(&cwd, here)?,
                local: working_dir::local_path(&cwd, here),
            })
        });
        match directory {
            Some(directory) => self.directories.insert(change.session, directory),
            None => self.directories.remove(&change.session),
        };
    }

    /// The directory on this machine that the shell of `session` reported.
    pub fn local_directory(&self, session: u128) -> Option<&Path> {
        self.directories.get(&session)?.local.as_deref()
    }

    /// Focuses the first column whose pane matches `wanted`, putting away the pane over the columns, and tells whether there was one.
    pub fn focus_where(&mut self, wanted: impl Fn(&P) -> bool) -> bool {
        let Some(index) = self.strip.items().position(wanted) else {
            return false;
        };
        self.strip.focus(index);
        self.drop_down.put_away();
        true
    }

    /// The window title for the focused pane.
    pub fn title(&self, facts: impl Fn(&P) -> Facts) -> String {
        let title = match self.focused().map(facts) {
            Some(Facts::Terminal { session }) => session.and_then(|id| self.label(id)).cloned(),
            Some(Facts::Page { title }) => title,
            Some(Facts::Dashboard) | None => None,
        };
        title.unwrap_or_else(|| APP_TITLE.to_owned())
    }

    /// How the dashboard lists the terminals: those in the columns in strip order, and then the user's own over them.
    ///
    /// The editor over the columns is left out, as it is there only for the page it was opened from.
    pub fn rows(&self, facts: impl Fn(&P) -> Facts) -> Vec<(&P, RowContent)> {
        let columns = self.strip.items().map(|pane| (pane, false));
        let over = self.drop_down.held(Slot::Shell).map(|pane| (pane, true));
        columns
            .chain(over)
            .filter_map(|(pane, over_columns)| {
                let content = match facts(pane) {
                    Facts::Terminal { session } => RowContent::Terminal {
                        status: session.and_then(|id| self.status(id)),
                        directory: session.and_then(|id| self.label(id)).cloned(),
                        over_columns,
                    },
                    Facts::Dashboard | Facts::Page { .. } => return None,
                };
                Some((pane, content))
            })
            .collect()
    }

    /// What closing the focused pane comes to.
    pub fn close_request(&self, facts: impl Fn(&P) -> Facts) -> CloseRequest {
        // The dashboard belongs to the workspace, so it goes only with the workspace, once it is all that is left.
        match self.focused().map(facts) {
            Some(Facts::Dashboard) if self.strip.len() == 1 => CloseRequest::Quit,
            Some(Facts::Dashboard) => CloseRequest::Keep,
            _ => CloseRequest::Close,
        }
    }

    /// The directory the shell of `session` is in, as text to show.
    pub fn label(&self, session: u128) -> Option<&String> {
        Some(&self.directories.get(&session)?.label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::program_status::State;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum TestPane {
        Dashboard,
        Terminal(Option<u128>),
        Page(Option<&'static str>),
    }

    fn facts(pane: &TestPane) -> Facts {
        match pane {
            TestPane::Dashboard => Facts::Dashboard,
            TestPane::Terminal(session) => Facts::Terminal { session: *session },
            TestPane::Page(title) => Facts::Page {
                title: title.map(str::to_owned),
            },
        }
    }

    fn here() -> Locality {
        Locality {
            home: Some(PathBuf::from("/home/me")),
            host: "box".to_owned(),
        }
    }

    fn cwd(session: u128, cwd: &str) -> CwdChange {
        CwdChange {
            session,
            cwd: Some(cwd.to_owned()),
        }
    }

    fn workspace(panes: &[TestPane]) -> Workspace<TestPane> {
        let mut workspace = Workspace::new(TestPane::Dashboard);
        for pane in panes {
            workspace.strip_mut().open(pane.clone());
        }
        workspace
    }

    #[test]
    fn a_terminal_is_titled_by_the_directory_its_shell_reported() {
        let mut workspace = workspace(&[TestPane::Terminal(Some(1))]);
        workspace.record_cwd(cwd(1, "file://box/home/me/src"), &here());
        assert_eq!(workspace.title(facts), "~/src");
    }

    #[test]
    fn a_session_gives_the_directory_its_shell_reported() {
        let mut workspace = workspace(&[TestPane::Terminal(Some(1))]);
        workspace.record_cwd(cwd(1, "file://box/home/me/src"), &here());
        assert_eq!(
            workspace.local_directory(1),
            Some(Path::new("/home/me/src"))
        );
        assert_eq!(workspace.local_directory(2), None);
    }

    #[test]
    fn a_session_whose_shell_is_on_another_host_gives_no_directory() {
        let mut workspace = workspace(&[TestPane::Terminal(Some(1))]);
        workspace.record_cwd(cwd(1, "file://far/srv"), &here());
        assert_eq!(workspace.local_directory(1), None);
    }

    #[test]
    fn a_pane_with_nothing_to_show_takes_the_app_title() {
        assert_eq!(
            workspace(&[TestPane::Terminal(None)]).title(facts),
            APP_TITLE
        );
        assert_eq!(workspace(&[]).title(facts), APP_TITLE);
    }

    #[test]
    fn a_page_is_titled_by_its_own_title() {
        assert_eq!(
            workspace(&[TestPane::Page(Some("Servo"))]).title(facts),
            "Servo"
        );
        assert_eq!(workspace(&[TestPane::Page(None)]).title(facts), APP_TITLE);
    }

    #[test]
    fn the_dashboard_leaves_pages_out() {
        let workspace = workspace(&[TestPane::Page(None), TestPane::Terminal(None)]);
        let rows = workspace.rows(facts);
        assert_eq!(rows.len(), 1);
        assert_eq!(*rows[0].0, TestPane::Terminal(None));
    }

    #[test]
    fn a_directory_that_cannot_be_shown_is_forgotten() {
        let mut workspace = workspace(&[TestPane::Terminal(Some(1))]);
        workspace.record_cwd(cwd(1, "file://box/home/me/src"), &here());
        workspace.record_cwd(cwd(1, "not a url"), &here());
        assert_eq!(workspace.title(facts), APP_TITLE);
    }

    #[test]
    fn the_dashboard_lists_every_other_pane_in_order() {
        let mut workspace = workspace(&[TestPane::Terminal(Some(1)), TestPane::Terminal(None)]);
        workspace.record_cwd(cwd(1, "file://box/tmp"), &here());
        workspace.record_status(
            1,
            vec![Record {
                id: String::new(),
                state: "blocked".to_owned(),
                kind: None,
                progress: None,
                app: Some("claude".to_owned()),
                title: None,
                msg: None,
            }],
        );
        let rows = workspace.rows(facts);
        let contents: Vec<_> = rows.iter().map(|(_, content)| content.clone()).collect();
        assert_eq!(
            contents,
            vec![
                RowContent::Terminal {
                    status: Some(Summary {
                        state: State::Blocked,
                        kind: None,
                        progress: None,
                        app: Some("claude".to_owned()),
                        title: None,
                        msg: None,
                    }),
                    directory: Some("/tmp".to_owned()),
                    over_columns: false,
                },
                RowContent::Terminal {
                    status: None,
                    directory: None,
                    over_columns: false,
                },
            ]
        );
        assert_eq!(*rows[1].0, TestPane::Terminal(None));
    }

    #[test]
    fn the_dashboard_stays_while_other_panes_remain() {
        let mut workspace = workspace(&[TestPane::Terminal(None)]);
        assert_eq!(workspace.close_request(facts), CloseRequest::Close);
        workspace.focus_where(|pane| *pane == TestPane::Dashboard);
        assert_eq!(workspace.close_request(facts), CloseRequest::Keep);
    }

    #[test]
    fn closing_the_last_dashboard_ends_the_app() {
        assert_eq!(workspace(&[]).close_request(facts), CloseRequest::Quit);
    }
}
