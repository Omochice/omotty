use std::time::Instant;

/// One OSC 7501 record a program set in a session, with the fields the status is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Where the record sits in its session's tree, as a `/`-separated path with the root at `""`.
    pub id: String,
    /// The reported state, such as `"working"`, kept as text because programs may send states this app does not know.
    pub state: String,
    /// What the program waits for, kept as text like the state.
    pub kind: Option<String>,
    /// How far the work is, in percent.
    pub progress: Option<u8>,
    /// The program that set the record.
    pub app: Option<String>,
    /// A short title.
    pub title: Option<String>,
    /// A longer message.
    pub msg: Option<String>,
}

/// What the daemon reports about the program status of its sessions.
#[derive(Debug)]
pub enum StatusEvent {
    /// The whole OSC 7501 record set of one session after a change.
    Changed {
        /// The session the records belong to.
        session: u128,
        /// Every record the session holds now.
        records: Vec<Record>,
        /// When the daemon told of it.
        at: Instant,
    },
    /// No status arrives until [`Self::Available`]; the payload explains why.
    Unavailable(String),
    /// Status arrives from now on.
    Available {
        /// Every record each session holds already, by the session's id.
        held: Vec<(u128, Vec<Record>)>,
        /// When the daemon told of them.
        at: Instant,
    },
}

/// What a program reported over OSC 7501, ordered from the weakest claim on the user's attention to the strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Nothing is going on.
    Idle,
    /// The work finished.
    Done,
    /// The work is under way.
    Working,
    /// The work failed.
    Error,
    /// The program waits on the user.
    Blocked,
}

/// What a blocked program waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Leave to do something.
    Permission,
    /// An answer to a question.
    Question,
    /// Signing in.
    Auth,
}

/// The one status a session is shown with, taken from its strongest record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The state of the strongest record.
    pub state: State,
    /// What the record waits for, only when it is blocked and says so in a known word.
    pub kind: Option<Kind>,
    /// How far the work is, from 0 to 100 percent, only when the record is working and says so.
    pub progress: Option<u8>,
    /// The program that sent the record.
    pub app: Option<String>,
    /// The record's short title.
    pub title: Option<String>,
    /// The record's longer message.
    pub msg: Option<String>,
}

/// Every record one session holds, and which of the finished ones the user has already looked at.
#[derive(Debug, Default)]
pub struct Reports {
    records: Vec<Record>,
    // Kept whole rather than by id, so that a record reported anew with other content counts as not seen.
    seen: Vec<Record>,
}

impl Reports {
    /// Whether `records` are everything the session holds.
    pub fn are(&self, records: &[Record]) -> bool {
        self.records == records
    }

    /// Takes `records` as everything the session holds, without a program having just reported any of them.
    ///
    /// A record the user has seen stays seen.
    pub fn hold(&mut self, records: Vec<Record>) {
        self.seen.retain(|seen| records.contains(seen));
        self.records = records;
    }

    /// Takes `records` as everything the session reports now, one of them having just been reported, and returns the status to show when that report is what made it so.
    ///
    /// A record the user has seen stays seen while other records of the session change.
    pub fn replace(&mut self, records: Vec<Record>) -> Option<Summary> {
        // The daemon announces every report, so the same records arriving again mean a program said the same thing once more.
        // A record carries nothing that tells a second finish from the first, and hiding the second would lose news.
        let said_again = records == self.records;
        let before = self.summary();
        // Not while something else is shown, because that is then what a program keeps saying, as one at work does every few seconds.
        if said_again && before.is_none() {
            self.seen.clear();
        }
        self.hold(records);
        self.summary()
            .filter(|now| said_again || before.as_ref() != Some(now))
    }

    /// Notes that the user has looked at the session, so that what finished until now is no longer shown.
    pub fn see(&mut self) {
        // The daemon keeps a finished record until the program replaces it, as OSC 7501 leaves it to the terminal to say when the user has seen one.
        self.seen = self
            .records
            .iter()
            .filter(|record| matches!(parse_state(&record.state), Some(State::Done | State::Error)))
            .cloned()
            .collect();
    }

    /// The status to show for the session, or `None` when none of its records has a known state and is still to be seen.
    pub fn summary(&self) -> Option<Summary> {
        let (state, record) = self
            .records
            .iter()
            .filter(|record| !self.seen.contains(record))
            .filter_map(|record| Some((parse_state(&record.state)?, record)))
            .max_by_key(|(state, _)| *state)?;
        Some(Summary {
            state,
            kind: record
                .kind
                .as_deref()
                .filter(|_| state == State::Blocked)
                .and_then(parse_kind),
            progress: record
                .progress
                .filter(|progress| state == State::Working && *progress <= 100),
            app: app_of(record, &self.records),
            title: record.title.clone(),
            msg: record.msg.clone(),
        })
    }
}

fn app_of(record: &Record, records: &[Record]) -> Option<String> {
    let mut id = record.id.as_str();
    loop {
        let app = records
            .iter()
            .find(|candidate| candidate.id == id)
            .and_then(|candidate| candidate.app.clone());
        if app.is_some() || id.is_empty() {
            return app;
        }
        id = id.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}

fn parse_state(state: &str) -> Option<State> {
    match state {
        "idle" => Some(State::Idle),
        "done" => Some(State::Done),
        "working" => Some(State::Working),
        "error" => Some(State::Error),
        "blocked" => Some(State::Blocked),
        _ => None,
    }
}

fn parse_kind(kind: &str) -> Option<Kind> {
    match kind {
        "permission" => Some(Kind::Permission),
        "question" => Some(Kind::Question),
        "auth" => Some(Kind::Auth),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, state: &str) -> Record {
        Record {
            id: id.to_owned(),
            state: state.to_owned(),
            kind: None,
            progress: None,
            app: None,
            title: None,
            msg: None,
        }
    }

    fn reports(records: &[Record]) -> Reports {
        let mut reports = Reports::default();
        reports.replace(records.to_vec());
        reports
    }

    fn state_of(records: &[Record]) -> Option<State> {
        reports(records).summary().map(|summary| summary.state)
    }

    #[test]
    fn a_finished_record_the_user_has_seen_is_no_longer_shown() {
        for finished in ["done", "error"] {
            let mut reports = reports(&[record("", finished)]);
            reports.see();
            assert_eq!(reports.summary(), None, "{finished}");
        }
    }

    #[test]
    fn seeing_a_session_hides_nothing_that_is_still_going_on() {
        for ongoing in ["idle", "working", "blocked"] {
            let mut reports = reports(&[record("", ongoing)]);
            reports.see();
            assert!(reports.summary().is_some(), "{ongoing}");
        }
    }

    #[test]
    fn a_seen_record_stays_hidden_while_other_records_change() {
        let mut reports = reports(&[record("a", "done"), record("b", "working")]);
        reports.see();
        reports.replace(vec![record("a", "done"), record("b", "idle")]);
        assert_eq!(
            reports.summary().map(|summary| summary.state),
            Some(State::Idle)
        );
    }

    #[test]
    fn a_finish_reported_again_in_the_same_words_is_shown_again() {
        let mut reports = reports(&[record("", "done")]);
        reports.see();
        reports.replace(vec![record("", "done")]);
        assert_eq!(
            reports.summary().map(|summary| summary.state),
            Some(State::Done)
        );
    }

    #[test]
    fn a_finish_the_user_has_seen_stays_hidden_while_other_work_is_reported_again() {
        let records = [record("a", "error"), record("b", "working")];
        let mut reports = reports(&records);
        reports.see();
        let news = reports.replace(records.to_vec());
        assert_eq!(news.map(|summary| summary.state), Some(State::Working));
        let shown = reports.summary().map(|summary| summary.state);
        assert_eq!(shown, Some(State::Working));
    }

    #[test]
    fn work_that_finishes_again_is_shown_again() {
        let mut reports = reports(&[record("", "done")]);
        reports.see();
        reports.replace(vec![record("", "working")]);
        reports.replace(vec![record("", "done")]);
        assert_eq!(
            reports.summary().map(|summary| summary.state),
            Some(State::Done)
        );
    }

    #[test]
    fn a_seen_record_still_lends_its_app_to_the_records_under_it() {
        let mut root = record("", "done");
        root.app = Some("claude".to_owned());
        let mut reports = reports(&[root.clone()]);
        reports.see();
        reports.replace(vec![root, record("ask", "blocked")]);
        assert_eq!(
            reports.summary().and_then(|summary| summary.app),
            Some("claude".to_owned())
        );
    }

    #[test]
    fn records_with_an_unknown_state_are_left_out() {
        let records = [record("a", "sleeping"), record("b", "done")];
        assert_eq!(state_of(&records), Some(State::Done));
        assert_eq!(state_of(&[record("a", "sleeping")]), None);
        assert_eq!(state_of(&[]), None);
    }

    #[test]
    fn a_record_without_an_app_takes_the_nearest_ancestors() {
        let mut root = record("", "idle");
        root.app = Some("claude".to_owned());
        let mut build = record("build", "idle");
        build.app = Some("cargo".to_owned());
        let records = [root, build, record("build/test", "blocked")];
        assert_eq!(
            reports(&records).summary().and_then(|summary| summary.app),
            Some("cargo".to_owned())
        );
    }

    #[test]
    fn a_report_is_news_when_it_changes_what_is_shown_or_says_the_same_again() {
        let shown = |news: Option<Summary>| news.map(|news| news.state);
        let mut reports = Reports::default();
        let waiting = record("ask", "blocked");
        let mut report = |records: &[Record]| shown(reports.replace(records.to_vec()));
        assert_eq!(report(std::slice::from_ref(&waiting)), Some(State::Blocked));
        assert_eq!(report(std::slice::from_ref(&waiting)), Some(State::Blocked));
        let beside = record("other", "working");
        assert_eq!(report(&[waiting, beside.clone()]), None);
        assert_eq!(report(&[beside]), Some(State::Working));
    }

    fn waiting_for(state: &str, kind: &str) -> Record {
        let mut record = record("", state);
        record.kind = Some(kind.to_owned());
        record
    }

    fn kind_of(records: &[Record]) -> Option<Kind> {
        reports(records).summary().and_then(|summary| summary.kind)
    }

    #[test]
    fn a_blocked_record_says_what_it_waits_for() {
        for (word, kind) in [
            ("permission", Kind::Permission),
            ("question", Kind::Question),
            ("auth", Kind::Auth),
        ] {
            assert_eq!(
                kind_of(&[waiting_for("blocked", word)]),
                Some(kind),
                "{word}"
            );
        }
    }

    #[test]
    fn a_kind_on_a_record_that_is_not_blocked_is_ignored() {
        for state in ["idle", "done", "working", "error"] {
            assert_eq!(
                kind_of(&[waiting_for(state, "permission")]),
                None,
                "{state}"
            );
        }
    }

    #[test]
    fn an_unknown_kind_leaves_the_record_blocked_on_nothing_in_particular() {
        let records = [waiting_for("blocked", "coffee")];
        assert_eq!(state_of(&records), Some(State::Blocked));
        assert_eq!(kind_of(&records), None);
    }

    fn at(state: &str, progress: u8) -> Record {
        let mut record = record("", state);
        record.progress = Some(progress);
        record
    }

    fn progress_of(records: &[Record]) -> Option<u8> {
        reports(records)
            .summary()
            .and_then(|summary| summary.progress)
    }

    #[test]
    fn a_working_record_says_how_far_it_is() {
        for progress in [0, 40, 100] {
            assert_eq!(progress_of(&[at("working", progress)]), Some(progress));
        }
    }

    #[test]
    fn progress_past_the_end_is_ignored() {
        assert_eq!(progress_of(&[at("working", 101)]), None);
    }

    #[test]
    fn progress_on_a_record_that_is_not_working_is_ignored() {
        for state in ["idle", "done", "error", "blocked"] {
            assert_eq!(progress_of(&[at(state, 40)]), None, "{state}");
        }
    }

    #[test]
    fn a_seen_record_stays_hidden_while_another_record_advances() {
        let finished = record("a", "done");
        let advancing = |progress| {
            let mut record = at("working", progress);
            record.id = "b".to_owned();
            record
        };
        let mut reports = reports(&[finished.clone(), advancing(10)]);
        reports.see();
        reports.replace(vec![finished.clone(), advancing(20)]);
        reports.replace(vec![finished, record("b", "idle")]);
        assert_eq!(
            reports.summary().map(|summary| summary.state),
            Some(State::Idle)
        );
    }

    #[test]
    fn the_strongest_state_among_the_records_is_shown() {
        let records = [
            record("", "idle"),
            record("a", "done"),
            record("b", "working"),
        ];
        assert_eq!(state_of(&records), Some(State::Working));
        let records = [record("a", "working"), record("b", "error")];
        assert_eq!(state_of(&records), Some(State::Error));
        let records = [record("a", "error"), record("b", "blocked")];
        assert_eq!(state_of(&records), Some(State::Blocked));
    }
}
