//! The words a terminal calls the user with.

use crate::domain::display_text::without_bidi_controls;
use crate::domain::program_status::{Kind, State, Summary};
use crate::port::notifier::Notification;

/// The most characters taken over from any one thing a program said.
const LONGEST: usize = 200;

/// Says what became of the program that reported `status` in a terminal whose shell is in `directory`.
pub fn notification(status: &Summary, directory: Option<&str>) -> Notification {
    let program = status
        .app
        .as_deref()
        .and_then(line)
        .unwrap_or_else(|| "A terminal".to_owned());
    let parts = [directory, status.title.as_deref(), status.msg.as_deref()];
    Notification {
        title: format!("{program} {}", what_happened(status)),
        body: parts
            .into_iter()
            .flatten()
            .filter_map(line)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn what_happened(status: &Summary) -> &'static str {
    match (status.state, status.kind) {
        (State::Blocked, Some(Kind::Permission)) => "waits for permission",
        (State::Blocked, Some(Kind::Question)) => "waits for an answer",
        (State::Blocked, Some(Kind::Auth)) => "waits for you to sign in",
        (State::Blocked, None) => "waits for you",
        (State::Error, _) => "failed",
        (State::Done, _) => "is done",
        (State::Working, _) => "is working",
        (State::Idle, _) => "is idle",
    }
}

/// `text` as one line of bounded length, or `None` when nothing of it can be read.
fn line(text: &str) -> Option<String> {
    let visible = without_bidi_controls(text).replace(char::is_control, " ");
    let mut chars = visible.trim().chars();
    let mut line: String = chars.by_ref().take(LONGEST).collect();
    if chars.next().is_some() {
        line.push('…');
    }
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocked() -> Summary {
        Summary {
            state: State::Blocked,
            kind: None,
            progress: None,
            app: Some("claude".to_owned()),
            title: None,
            msg: None,
        }
    }

    #[test]
    fn a_waiting_program_is_named_with_what_it_waits_for() {
        for (kind, title) in [
            (Some(Kind::Permission), "claude waits for permission"),
            (Some(Kind::Question), "claude waits for an answer"),
            (Some(Kind::Auth), "claude waits for you to sign in"),
            (None, "claude waits for you"),
        ] {
            let status = Summary { kind, ..blocked() };
            assert_eq!(notification(&status, None).title, title);
        }
    }

    #[test]
    fn a_program_that_ended_says_how() {
        for (state, title) in [
            (State::Done, "claude is done"),
            (State::Error, "claude failed"),
        ] {
            let status = Summary { state, ..blocked() };
            assert_eq!(notification(&status, None).title, title);
        }
    }

    #[test]
    fn a_program_without_a_name_is_called_a_terminal() {
        for app in [None, Some(String::new())] {
            let status = Summary { app, ..blocked() };
            assert_eq!(
                notification(&status, None).title,
                "A terminal waits for you"
            );
        }
    }

    #[test]
    fn the_body_says_where_and_then_what_the_program_said() {
        let status = Summary {
            title: Some("deploy".to_owned()),
            msg: Some("push to main?".to_owned()),
            ..blocked()
        };
        assert_eq!(
            notification(&status, Some("~/src")).body,
            "~/src\ndeploy\npush to main?"
        );
        assert_eq!(notification(&blocked(), None).body, "");
    }

    #[test]
    fn what_a_program_said_cannot_break_out_of_its_line_or_turn_it_around() {
        let status = Summary {
            msg: Some("a\n\u{1b}\u{202e}b".to_owned()),
            ..blocked()
        };
        assert_eq!(notification(&status, None).body, "a  b");
    }

    #[test]
    fn a_long_message_is_cut() {
        let status = Summary {
            msg: Some("あ".repeat(LONGEST + 1)),
            ..blocked()
        };
        let body = notification(&status, None).body;
        assert_eq!(body, format!("{}…", "あ".repeat(LONGEST)));
    }
}
