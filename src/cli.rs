//! What omotty does when started with arguments: speaks to the window that is open already.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;

use crate::default_browser;
use crate::request::ask::{Asked, Request, ask};
use crate::request::sockets;
use crate::request::{session_text, web_address};

/// Which session a program runs in, set by the felis daemon.
const SESSION: &str = "FELIS_SESSION_ID";

/// How omotty is started.
pub const USAGE: &str = "\
Usage:
  omotty                                  Open the window.
  omotty open <url>                       Open a page next to this terminal.
  omotty open <directory>                 Open a terminal next to this one, in the directory.
  omotty run [--cwd <dir>] -- <command>   Run the command in a terminal next to this one.
  omotty <address>                        Open the address as $BROWSER is asked to:
                                          a web address next to this terminal when omotty shows it,
                                          and anything else with the default application.

What opens a terminal prints the id of its felis session, for 'felis sessions send <id>' and the like.
";

/// What the arguments ask for.
#[derive(Debug, PartialEq, Eq)]
pub enum Invocation {
    /// The window.
    Window,
    /// The text of [`USAGE`].
    Help,
    /// Something next to the terminal.
    Ask(Errand),
    /// An address shown wherever it can be.
    Browse(OsString),
}

/// What to open next to the terminal.
#[derive(Debug, PartialEq, Eq)]
pub enum Errand {
    /// A page, or a terminal in a directory.
    Open(OsString),
    /// A terminal that runs a command.
    Run {
        /// The directory the command starts in, or nothing for the current one.
        cwd: Option<OsString>,
        /// The program and its arguments.
        command: Vec<OsString>,
    },
}

/// Reads `args`, the arguments after the program's name, or returns `None` when they make no sense.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Option<Invocation> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Some(Invocation::Window);
    };
    let rest: Vec<OsString> = args.collect();
    match (first.to_str(), rest.as_slice()) {
        (Some("-h" | "--help"), []) => Some(Invocation::Help),
        (Some("open"), [target]) if !is_option(target) => {
            Some(Invocation::Ask(Errand::Open(target.clone())))
        }
        (Some("run"), rest) => {
            let (cwd, rest) = match rest {
                [option, cwd, rest @ ..] if option == "--cwd" => (Some(cwd.clone()), rest),
                rest => (None, rest),
            };
            let command = match rest {
                [end, command @ ..] if end == "--" && !command.is_empty() => command.to_vec(),
                _ => return None,
            };
            Some(Invocation::Ask(Errand::Run { cwd, command }))
        }
        (Some("open"), _) => None,
        (_, []) if !is_option(&first) => Some(Invocation::Browse(first)),
        _ => None,
    }
}

fn is_option(arg: &OsString) -> bool {
    arg.as_encoded_bytes().starts_with(b"-")
}

/// Has the window do `errand`, and prints the session of the terminal that opened if one did.
///
/// With a window of a version that does not tell the session, it only leaves a note on stderr and succeeds.
///
/// # Errors
/// Fails with what to tell the user when it was not done, or when the window did not learn the session of the terminal in time.
pub fn run(errand: Errand) -> anyhow::Result<()> {
    let request = request(errand)?;
    let terminal = !matches!(request, Request::OpenPage { .. });
    tell(put(request)?, terminal, &mut io::stdout())
}

/// Writes to `out` what a script reads of `asked`, which was about a terminal or a page.
fn tell(asked: Asked, terminal: bool, out: &mut impl Write) -> anyhow::Result<()> {
    match asked {
        Asked::Done {
            session: Some(session),
        } => {
            writeln!(out, "{}", session_text(session)).context("print the session of the terminal")
        }
        Asked::Done { session: None } => {
            // No failure, as such a window did all it was ever asked for, and scripts that need no session go on working until it is closed.
            if terminal {
                eprintln!(
                    "omotty: the terminal is open, but the window is of a version of omotty that does not tell its session"
                );
            }
            Ok(())
        }
        Asked::Refused(reason) => anyhow::bail!(reason),
        Asked::NobodyThere => anyhow::bail!("no running omotty shows this terminal"),
    }
}

/// Shows `address` next to the terminal when it is a web address and the window that shows the terminal takes it, and with the default application otherwise.
///
/// # Errors
/// Fails when it is shown in neither.
// What omotty cannot show still opens somewhere, because a program told to use `BROWSER` hands it local files too, may run after the window has closed, and may ask for more columns than it can have.
pub fn browse(address: &OsString) -> anyhow::Result<ExitCode> {
    let page = address.to_str().filter(|text| web_address(text).is_some());
    if let Some(url) = page {
        let request = Request::OpenPage {
            url: url.to_owned(),
        };
        if is_shown(put(request)) {
            return Ok(ExitCode::SUCCESS);
        }
    }
    default_browser::hand_over(address)
}

/// Whether the page is open next to the terminal, going by what became of asking for it.
fn is_shown(asked: anyhow::Result<Asked>) -> bool {
    match asked {
        Ok(Asked::Done { .. }) => true,
        Ok(Asked::Refused(reason)) => {
            eprintln!("omotty: opening the page in the default browser: {reason}");
            false
        }
        Ok(Asked::NobodyThere) | Err(_) => false,
    }
}

fn put(request: Request) -> anyhow::Result<Asked> {
    let session = std::env::var(SESSION)
        .ok()
        .context("only a program in a terminal of omotty can ask for this")?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("start the tokio runtime")?
        .block_on(ask(&sockets::directory(), &session, request))
}

fn request(errand: Errand) -> anyhow::Result<Request> {
    Ok(match errand {
        Errand::Open(target) => match target.to_str().and_then(web_address) {
            Some(url) => Request::OpenPage { url: url.into() },
            None => Request::OpenTerminal {
                directory: directory(Path::new(&target)).with_context(|| {
                    format!(
                        "{} is neither an http or https address nor a directory",
                        target.display()
                    )
                })?,
            },
        },
        Errand::Run { cwd, command } => {
            let cwd = cwd.map_or_else(|| PathBuf::from("."), PathBuf::from);
            Request::RunCommand {
                directory: directory(&cwd)
                    .with_context(|| format!("{} is not a directory", cwd.display()))?,
                command: command.into_iter().map(text).collect::<Result<_, _>>()?,
            }
        }
    })
}

/// The absolute path of the directory at `path`.
fn directory(path: &Path) -> anyhow::Result<String> {
    let path = fs::canonicalize(path)?;
    anyhow::ensure!(path.is_dir(), "it is something else");
    text(path.into_os_string())
}

fn text(arg: OsString) -> anyhow::Result<String> {
    arg.into_string()
        .map_err(|arg| anyhow::anyhow!("{} is not UTF-8", arg.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Option<Invocation> {
        parse(args.iter().map(OsString::from))
    }

    fn run_of(cwd: Option<&str>, command: &[&str]) -> Option<Invocation> {
        Some(Invocation::Ask(Errand::Run {
            cwd: cwd.map(OsString::from),
            command: command.iter().map(OsString::from).collect(),
        }))
    }

    #[test]
    fn without_arguments_the_window_opens() {
        assert_eq!(parsed(&[]), Some(Invocation::Window));
    }

    #[test]
    fn open_takes_one_target() {
        for target in ["https://example.test/", "src"] {
            assert_eq!(
                parsed(&["open", target]),
                Some(Invocation::Ask(Errand::Open(target.into())))
            );
        }
        for args in [&["open"][..], &["open", "a", "b"], &["open", "--new"]] {
            assert_eq!(parsed(args), None, "{args:?}");
        }
    }

    #[test]
    fn run_takes_everything_after_the_dashes_as_the_command() {
        assert_eq!(
            parsed(&["run", "--", "make", "--cwd", "--", "x"]),
            run_of(None, &["make", "--cwd", "--", "x"])
        );
        assert_eq!(
            parsed(&["run", "--cwd", "/srv", "--", "make"]),
            run_of(Some("/srv"), &["make"])
        );
        for args in [
            &["run"][..],
            &["run", "make"],
            &["run", "--"],
            &["run", "--cwd", "--", "make"],
        ] {
            assert_eq!(parsed(args), None, "{args:?}");
        }
    }

    #[test]
    fn an_address_alone_is_what_a_browser_is_given() {
        assert_eq!(
            parsed(&["https://example.test/"]),
            Some(Invocation::Browse("https://example.test/".into()))
        );
        for args in [&["--version"][..], &["https://example.test/", "more"]] {
            assert_eq!(parsed(args), None, "{args:?}");
        }
    }

    #[test]
    fn a_web_address_asks_for_a_page_and_a_directory_for_a_terminal() {
        let open = |target: &str| request(Errand::Open(target.into()));
        assert_eq!(
            open("https://example.test").unwrap(),
            Request::OpenPage {
                url: "https://example.test/".to_owned()
            }
        );
        assert_eq!(
            open("/..").unwrap(),
            Request::OpenTerminal {
                directory: "/".to_owned()
            }
        );
        for target in ["file:///etc", "/etc/passwd", "no such directory", ""] {
            assert!(open(target).is_err(), "{target}");
        }
    }

    #[test]
    fn a_terminal_is_told_by_one_line_with_its_session_and_nothing_else_is() {
        let said = |asked, terminal| {
            let mut out = Vec::new();
            let told = tell(asked, terminal, &mut out);
            (told.is_ok(), String::from_utf8(out).unwrap())
        };
        let done = |session| Asked::Done { session };
        assert_eq!(
            said(done(Some(255)), true),
            (true, "000000000000000000000000000000ff\n".to_owned())
        );
        for (asked, terminal, succeeds) in [
            (done(None), false, true),
            (done(None), true, true),
            (Asked::Refused("no".to_owned()), true, false),
            (Asked::NobodyThere, true, false),
        ] {
            assert_eq!(said(asked, terminal), (succeeds, String::new()));
        }
    }

    #[test]
    fn a_page_the_window_does_not_show_is_left_to_the_default_browser() {
        assert!(is_shown(Ok(Asked::Done { session: None })));
        for asked in [
            Ok(Asked::Refused("no".to_owned())),
            Ok(Asked::NobodyThere),
            Err(anyhow::anyhow!("it did not answer")),
        ] {
            let what = format!("{asked:?}");
            assert!(!is_shown(asked), "{what}");
        }
    }

    #[test]
    fn a_command_runs_where_it_was_asked_for() {
        let here = fs::canonicalize(".").unwrap();
        let asked = request(Errand::Run {
            cwd: None,
            command: vec!["make".into()],
        });
        assert_eq!(
            asked.unwrap(),
            Request::RunCommand {
                directory: here.to_str().unwrap().to_owned(),
                command: vec!["make".to_owned()],
            }
        );
    }
}
