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
        &notification.title,
        &notification.body,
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
