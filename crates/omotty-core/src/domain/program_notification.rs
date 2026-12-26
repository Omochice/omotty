//! What a program asks to have shown to the user as a notification of the desktop.

use crate::domain::display_text::line;

/// The words of a notification a program sent, fit to be shown outside its terminal.
///
/// Two are equal when they read the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramNotification {
    title: Option<String>,
    body: Option<String>,
}

impl ProgramNotification {
    /// Reads what a program sent, or returns `None` when nothing of it can be read.
    pub fn read(title: Option<&str>, body: &str) -> Option<Self> {
        let title = title.and_then(line);
        let body = line(body);
        (title.is_some() || body.is_some()).then_some(Self { title, body })
    }

    /// The title in one line, when the program gave one.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// The text under the title in one line, when the program gave one.
    pub fn body(&self) -> Option<&str> {
        self.body.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_keeps_what_its_program_said() {
        let said = ProgramNotification::read(Some("make"), "build done").unwrap();
        assert_eq!(said.title(), Some("make"));
        assert_eq!(said.body(), Some("build done"));
    }

    #[test]
    fn controls_and_line_breaks_are_taken_out_of_both_parts() {
        let said = ProgramNotification::read(Some("a\u{1b}b"), "c\n\u{202e}d").unwrap();
        assert_eq!(said.title(), Some("a b"));
        assert_eq!(said.body(), Some("c d"));
    }

    #[test]
    fn overlong_parts_are_cut() {
        let long = "x".repeat(10_000);
        let said = ProgramNotification::read(Some(&long), &long).unwrap();
        for part in [said.title(), said.body()] {
            assert!(part.is_some_and(|part| part.chars().count() < 300));
        }
    }

    #[test]
    fn a_part_that_cannot_be_read_is_left_out() {
        let titled = ProgramNotification::read(Some("done"), "").unwrap();
        assert_eq!(titled.body(), None);
        let untitled = ProgramNotification::read(Some(" \u{7}"), "done").unwrap();
        assert_eq!(untitled.title(), None);
    }

    #[test]
    fn a_notification_of_which_nothing_can_be_read_is_none() {
        assert_eq!(ProgramNotification::read(None, " \n"), None);
        assert_eq!(ProgramNotification::read(Some("\u{200f}"), "\u{1b}"), None);
    }
}
