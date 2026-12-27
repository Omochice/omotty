/// The tag omotty puts on the sessions it creates, so that it reattaches only its own.
pub const SESSION_TAG: &str = "omotty";

/// A session as the daemon lists it, with only what the choice of sessions to reattach reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSession {
    /// The daemon's id for the session.
    pub id: u128,
    /// Where the session falls in the daemon's creation order.
    pub sequence: u64,
    /// The labels set on the session.
    pub tags: Vec<String>,
    /// Whether some window shows the session.
    pub attached: bool,
    /// Whether the session's shell has exited.
    pub exited: bool,
}

/// The ids of the sessions omotty left running when it last quit, oldest first.
pub fn sessions_to_reattach(mut listed: Vec<ListedSession>) -> Vec<u128> {
    // An exited session is skipped because attaching keeps it alive while its shell never returns.
    listed.retain(|session| {
        !session.attached && !session.exited && session.tags.iter().any(|tag| tag == SESSION_TAG)
    });
    listed.sort_by_key(|session| session.sequence);
    listed.into_iter().map(|session| session.id).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn parked(id: u128, sequence: u64) -> ListedSession {
        ListedSession {
            id,
            sequence,
            tags: vec![SESSION_TAG.to_owned()],
            attached: false,
            exited: false,
        }
    }

    /// The sessions `ids` as the daemon lists them after an earlier window left them behind, the oldest first.
    pub(crate) fn listed(ids: &[u128]) -> Vec<ListedSession> {
        ids.iter()
            .zip(1..)
            .map(|(&id, sequence)| parked(id, sequence))
            .collect()
    }

    #[test]
    fn parked_omotty_sessions_come_back_in_creation_order() {
        let listed = vec![parked(2, 20), parked(1, 10), parked(3, 30)];
        assert_eq!(sessions_to_reattach(listed), vec![1, 2, 3]);
    }

    #[test]
    fn sessions_of_other_clients_stay_where_they_are() {
        let untagged = ListedSession {
            tags: Vec::new(),
            ..parked(1, 10)
        };
        let tagged_by_someone_else = ListedSession {
            tags: vec!["work".to_owned()],
            ..parked(2, 20)
        };
        assert_eq!(
            sessions_to_reattach(vec![untagged, tagged_by_someone_else]),
            Vec::<u128>::new()
        );
    }

    #[test]
    fn a_session_shown_elsewhere_or_whose_shell_exited_is_left_alone() {
        let shown = ListedSession {
            attached: true,
            ..parked(1, 10)
        };
        let exited = ListedSession {
            exited: true,
            ..parked(2, 20)
        };
        assert_eq!(
            sessions_to_reattach(vec![shown, exited, parked(3, 30)]),
            vec![3]
        );
    }
}
