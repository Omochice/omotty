/// One OSC 7501 record a program set in a session, with the fields the status is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Where the record sits in its session's tree, as a `/`-separated path with the root at `""`.
    pub id: String,
    /// The reported state, such as `"working"`, kept as text because programs may send states this app does not know.
    pub state: String,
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
    },
    /// No further status will arrive; the payload explains why.
    Unavailable(String),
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

/// The one status a session is shown with, taken from its strongest record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The state of the strongest record.
    pub state: State,
    /// The program that sent the record.
    pub app: Option<String>,
    /// The record's short title.
    pub title: Option<String>,
    /// The record's longer message.
    pub msg: Option<String>,
}

/// Every record one session holds.
#[derive(Debug, Default)]
pub struct Reports {
    records: Vec<Record>,
}

impl Reports {
    /// Takes `records` as everything the session reports now.
    pub fn replace(&mut self, records: Vec<Record>) {
        self.records = records;
    }

    /// The status to show for the session, or `None` when none of its records has a known state.
    pub fn summary(&self) -> Option<Summary> {
        let (state, record) = self
            .records
            .iter()
            .filter_map(|record| Some((parse_state(&record.state)?, record)))
            .max_by_key(|(state, _)| *state)?;
        Some(Summary {
            state,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, state: &str) -> Record {
        Record {
            id: id.to_owned(),
            state: state.to_owned(),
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
