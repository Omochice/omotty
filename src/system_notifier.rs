//! The notifications of the user's desktop, raised through a command the desktop comes with.

use std::process::{Command, Stdio};
use std::thread;

use omotty_core::port::notifier::{Notification, Notifier};

/// Raises notifications under the name of the command that shows them.
// A command rather than `UNUserNotificationCenter`, which ends a process that was not started from an application bundle, as omotty is not.
pub struct SystemNotifier;

impl Notifier for SystemNotifier {
    fn notify(&self, notification: &Notification) {
        let mut command = command(notification);
        // On a thread of its own rather than spawned and forgotten, because a child nobody waits for stays behind as a zombie.
        thread::spawn(
            move || match command.stdin(Stdio::null()).stdout(Stdio::null()).status() {
                Ok(status) if status.success() => {}
                Ok(status) => eprintln!("omotty: raise a notification: {status}"),
                Err(err) => eprintln!("omotty: raise a notification: {err}"),
            },
        );
    }
}

#[cfg(target_os = "macos")]
fn command(notification: &Notification) -> Command {
    let Notification { title, body } = notification;
    // Without a body, blank ones included, macOS puts the title in its place and the name of the script editor on top.
    let (title, body) = if body.is_empty() {
        ("omotty", title)
    } else {
        (title.as_str(), body)
    };
    let mut command = Command::new("/usr/bin/osascript");
    // The text goes in as arguments rather than into the script, because it holds what programs said and would be run there.
    command.args([
        "-e",
        "on run argv",
        "-e",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "-e",
        "end run",
        "--",
        title,
        body,
    ]);
    command
}

#[cfg(not(target_os = "macos"))]
fn command(notification: &Notification) -> Command {
    let mut command = Command::new("notify-send");
    command.args([
        "--app-name=omotty",
        "--",
        &notification.title,
        &notification.body,
    ]);
    command
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// The title and the body that macOS is handed for a notification of `title` and `body`.
    fn handed_over(title: &str, body: &str) -> Vec<String> {
        let command = command(&Notification {
            title: title.to_owned(),
            body: body.to_owned(),
        });
        let words = command.get_args().skip_while(|arg| *arg != "--").skip(1);
        words.map(|arg| arg.to_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn a_notification_keeps_its_title_over_its_body() {
        assert_eq!(handed_over("make", "build done"), ["make", "build done"]);
    }

    #[test]
    fn a_notification_of_only_a_title_goes_under_the_name_of_the_app() {
        assert_eq!(
            handed_over("claude waits for you", ""),
            ["omotty", "claude waits for you"]
        );
    }
}
