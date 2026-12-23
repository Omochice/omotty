//! The words a terminal calls the user with.

use crate::domain::display_text::line;
use crate::domain::program_notification::ProgramNotification;
use crate::domain::program_status::{Kind, State, Summary};
use crate::port::notifier::Notification;

/// Says what became of the program that reported `status` in a terminal whose shell is in `directory`.
pub fn notification(status: &Summary, directory: Option<&str>) -> Notification {
    let program = status
        .app
        .as_deref()
        .and_then(line)
        .unwrap_or_else(|| "A terminal".to_owned());
    Notification {
        title: format!("{program} {}", what_happened(status)),
        body: body([directory, status.title.as_deref(), status.msg.as_deref()]),
    }
}

/// Passes on what a program `said` in a terminal whose shell is in `directory`.
pub fn passed_on(said: &ProgramNotification, directory: Option<&str>) -> Notification {
    Notification {
        title: said.title().unwrap_or("A terminal has news").to_owned(),
        body: body([directory, said.body()]),
    }
}

/// Those of `parts` that can be read, each on a line of its own.
fn body<const N: usize>(parts: [Option<&str>; N]) -> String {
    let lines: Vec<_> = parts.into_iter().flatten().filter_map(line).collect();
    lines.join("\n")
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
    fn what_a_program_says_is_passed_on_with_where_it_is() {
        let said = ProgramNotification::read(Some("make"), "build done").unwrap();
        assert_eq!(
            passed_on(&said, Some("~/src")),
            Notification {
                title: "make".to_owned(),
                body: "~/src\nbuild done".to_owned(),
            }
        );
    }

    #[test]
    fn what_a_program_says_without_a_title_is_said_by_a_terminal() {
        let said = ProgramNotification::read(None, "build done").unwrap();
        assert_eq!(
            passed_on(&said, None),
            Notification {
                title: "A terminal has news".to_owned(),
                body: "build done".to_owned(),
            }
        );
    }

    #[test]
    fn what_a_program_said_cannot_break_out_of_its_line() {
        let status = Summary {
            msg: Some("a\nb".to_owned()),
            ..blocked()
        };
        assert_eq!(notification(&status, None).body, "a b");
    }
}
