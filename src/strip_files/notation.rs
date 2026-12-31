//! How the columns of a window are written down.
//!
//! ```json
//! {
//!   "version": 1,
//!   "columns": [
//!     { "width": "half", "shows": "dashboard" },
//!     { "width": "full", "shows": { "terminal": { "session": "0190…", "command": ["make", "test"], "directory": "/src" } } },
//!     { "width": "half", "shows": { "page": "https://example.com/" }, "unsettled": true }
//!   ],
//!   "focused": 1,
//!   "drop-down": { "session": "0190…" },
//!   "closing": ["0190…"],
//!   "closed": [{ "session": "0190…", "directory": "/src" }]
//! }
//! ```

use std::path::PathBuf;

use anyhow::Context as _;
use omotty_core::domain::strip::{Column, Share};
use omotty_core::port::pages::Url;
use omotty_core::port::strip_store::{SavedPage, SavedPane, SavedStrip, SavedTerminal};
use omotty_core::port::terminals::Command;
use serde::{Deserialize, Serialize};

/// Raised when a file of the version before can no longer be read as one of this version.
const VERSION: u32 = 1;

#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct StripText {
    version: u32,
    columns: Vec<ColumnText>,
    focused: usize,
    /// Missing in the files of a version of omotty without one.
    #[serde(default, rename = "drop-down", skip_serializing_if = "Option::is_none")]
    drop_down: Option<TerminalText>,
    /// The sessions of the closed terminals, which are about to end.
    closing: Vec<String>,
    /// What else is known of those terminals, of which the files of an older version of omotty say nothing.
    // Beside the sessions rather than in place of them, so that such a version can still read the files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    closed: Vec<TerminalText>,
}

#[derive(Serialize, Deserialize)]
struct ColumnText {
    /// The share of the window the column takes, which is one of its height while the columns are stacked.
    // Not named after the share, as the files there are could then not be read.
    width: WidthText,
    shows: PaneText,
    /// Whether it is a page that had not settled, of which the files of an older version of omotty say nothing.
    // Beside the page rather than in it, so that such a version can still read the files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unsettled: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum WidthText {
    OneThird,
    Half,
    TwoThirds,
    Full,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum PaneText {
    Dashboard,
    Terminal(TerminalText),
    Page(String),
}

#[derive(Serialize, Deserialize)]
struct TerminalText {
    /// In hexadecimal, as felis names a session, because JSON readers lose digits of a number this long.
    session: String,
    /// The program and its arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    directory: Option<PathBuf>,
}

/// `strip` as text for [`strip`] to read.
pub fn text(strip: &SavedStrip) -> String {
    let columns = strip.columns.iter().map(|column| ColumnText {
        width: match column.share {
            Share::OneThird => WidthText::OneThird,
            Share::Half => WidthText::Half,
            Share::TwoThirds => WidthText::TwoThirds,
            Share::Full => WidthText::Full,
        },
        shows: match &column.item {
            SavedPane::Dashboard => PaneText::Dashboard,
            SavedPane::Terminal(terminal) => PaneText::Terminal(terminal_text(terminal)),
            SavedPane::Page(page) => PaneText::Page(page.url.to_string()),
        },
        unsettled: matches!(&column.item, SavedPane::Page(page) if !page.settled),
    });
    let written = StripText {
        version: VERSION,
        columns: columns.collect(),
        focused: strip.focused,
        drop_down: strip.drop_down.as_ref().map(terminal_text),
        closing: strip
            .closing
            .iter()
            .map(|terminal| session_text(terminal.session))
            .collect(),
        closed: strip.closing.iter().map(terminal_text).collect(),
    };
    serde_json::to_string_pretty(&written).expect("it holds nothing but text and numbers")
}

fn terminal_text(terminal: &SavedTerminal) -> TerminalText {
    TerminalText {
        session: session_text(terminal.session),
        command: terminal.command.as_ref().map(|command| {
            let program = std::iter::once(&command.program);
            program.chain(&command.args).cloned().collect()
        }),
        // JSON has no way to write a path that is no text, and the rest is worth keeping without it.
        directory: terminal
            .directory
            .clone()
            .filter(|directory| directory.to_str().is_some()),
    }
}

fn session_text(session: u128) -> String {
    format!("{session:032x}")
}

/// The strip that `text` is the notation of.
///
/// # Errors
/// Fails when `text` is no such notation, or that of another version.
pub fn strip(text: &str) -> anyhow::Result<SavedStrip> {
    let Versioned { version } = serde_json::from_str(text)?;
    anyhow::ensure!(version == VERSION, "it is of version {version}");
    let written: StripText = serde_json::from_str(text)?;
    let known = written.closed.into_iter().map(terminal);
    let known: Vec<SavedTerminal> = known.collect::<anyhow::Result<_>>()?;
    let closing = |id: String| {
        let session = session(&id)?;
        let known = known.iter().find(|known| known.session == session);
        Ok(known.map_or_else(|| SavedTerminal::of(session), SavedTerminal::clone))
    };
    Ok(SavedStrip {
        columns: written
            .columns
            .into_iter()
            .map(column)
            .collect::<anyhow::Result<_>>()?,
        focused: written.focused,
        drop_down: written.drop_down.map(terminal).transpose()?,
        closing: written
            .closing
            .into_iter()
            .map(closing)
            .collect::<anyhow::Result<_>>()?,
    })
}

fn column(written: ColumnText) -> anyhow::Result<Column<SavedPane>> {
    Ok(Column {
        share: match written.width {
            WidthText::OneThird => Share::OneThird,
            WidthText::Half => Share::Half,
            WidthText::TwoThirds => Share::TwoThirds,
            WidthText::Full => Share::Full,
        },
        item: match written.shows {
            PaneText::Dashboard => SavedPane::Dashboard,
            PaneText::Terminal(written) => SavedPane::Terminal(terminal(written)?),
            PaneText::Page(address) => SavedPane::Page(SavedPage {
                url: Url::parse(&address).with_context(|| format!("{address} is no address"))?,
                settled: !written.unsettled,
            }),
        },
    })
}

fn terminal(written: TerminalText) -> anyhow::Result<SavedTerminal> {
    Ok(SavedTerminal {
        session: session(&written.session)?,
        command: written.command.map(command).transpose()?,
        directory: written.directory,
    })
}

fn session(id: &str) -> anyhow::Result<u128> {
    u128::from_str_radix(id, 16).with_context(|| format!("{id} is no session"))
}

fn command(words: Vec<String>) -> anyhow::Result<Command> {
    let mut words = words.into_iter();
    Ok(Command {
        program: words.next().context("a command has no program")?,
        args: words.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_kind() -> SavedStrip {
        let column = |share, item| Column { item, share };
        SavedStrip {
            columns: vec![
                column(Share::OneThird, SavedPane::attached_to(7)),
                column(Share::Half, SavedPane::Dashboard),
                column(
                    Share::TwoThirds,
                    SavedPane::Terminal(SavedTerminal {
                        session: u128::MAX,
                        command: Some(Command {
                            program: "claude".to_owned(),
                            args: vec!["say \"hi\"\n".to_owned(), String::new()],
                        }),
                        directory: Some(PathBuf::from("/srv/ちぃ")),
                    }),
                ),
                column(
                    Share::Full,
                    SavedPane::Page(SavedPage {
                        url: Url::parse("https://example.test/a?b#c").unwrap(),
                        settled: false,
                    }),
                ),
            ],
            focused: 2,
            drop_down: Some(SavedTerminal::of(8)),
            closing: vec![SavedTerminal {
                session: 1,
                command: Some(Command {
                    program: "make".to_owned(),
                    args: Vec::new(),
                }),
                directory: Some(PathBuf::from("/src")),
            }],
        }
    }

    #[test]
    fn a_strip_is_read_as_it_was_written() {
        assert_eq!(strip(&text(&every_kind())).unwrap(), every_kind());
    }

    #[test]
    fn a_page_of_which_nothing_is_said_had_settled() {
        let mut settled = every_kind();
        let SavedPane::Page(page) = &mut settled.columns[3].item else {
            panic!("the fourth column is a page");
        };
        page.settled = true;
        assert!(text(&every_kind()).contains("unsettled"));
        assert!(!text(&settled).contains("unsettled"));
        assert_eq!(strip(&text(&settled)).unwrap(), settled);
    }

    #[test]
    fn a_strip_without_a_terminal_over_it_is_read_as_one() {
        let without = SavedStrip {
            drop_down: None,
            ..every_kind()
        };
        assert!(!text(&without).contains("drop-down"));
        assert_eq!(strip(&text(&without)).unwrap(), without);
    }

    #[test]
    fn closed_terminals_written_as_nothing_but_their_sessions_are_read_too() {
        let written = r#"{
            "version": 1,
            "columns": [{ "width": "half", "shows": "dashboard" }],
            "focused": 0,
            "closing": ["0000000000000000000000000000000a", "b"]
        }"#;
        assert_eq!(
            strip(written).unwrap().closing,
            [SavedTerminal::of(10), SavedTerminal::of(11)]
        );
    }

    #[test]
    fn an_older_omotty_still_reads_the_sessions_of_the_closed_terminals() {
        /// What such a version reads of them.
        #[derive(Deserialize)]
        struct Older {
            closing: Vec<String>,
        }
        let read: Older = serde_json::from_str(&text(&every_kind())).unwrap();
        assert_eq!(read.closing, [session_text(1)]);
    }

    #[test]
    fn a_directory_that_is_no_text_is_left_out() {
        use std::os::unix::ffi::OsStringExt as _;
        let mut saved = every_kind();
        let SavedPane::Terminal(terminal) = &mut saved.columns[2].item else {
            panic!("the third column is a terminal");
        };
        terminal.directory = Some(std::ffi::OsString::from_vec(vec![b'/', 0xff]).into());
        let read = strip(&text(&saved)).unwrap();
        let SavedPane::Terminal(terminal) = &mut saved.columns[2].item else {
            panic!("the third column is a terminal");
        };
        terminal.directory = None;
        assert_eq!(read, saved);
    }

    #[test]
    fn what_is_no_strip_is_an_error() {
        for (told, broken) in [
            ("empty", String::new()),
            ("no json", "columns".to_owned()),
            ("cut short", text(&every_kind()).split_off(40)),
            (
                "no session",
                text(&every_kind()).replace("0000000000000007", "seven"),
            ),
            ("no address", text(&every_kind()).replace("https:", "")),
            (
                "no width",
                text(&every_kind()).replace("one-third", "narrow"),
            ),
        ] {
            assert!(strip(&broken).is_err(), "{told}");
        }
    }

    #[test]
    fn a_strip_of_another_version_is_an_error_that_says_so() {
        let err = strip("{\"version\": 2, \"rows\": []}").unwrap_err();
        assert_eq!(err.to_string(), "it is of version 2");
    }
}
