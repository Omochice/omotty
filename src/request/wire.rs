//! What goes over the socket: one message from the program, and one answer to it, each a line of JSON.

use omotty_core::domain::address::is_web;
use omotty_core::port::pages::Url;
use serde::{Deserialize, Serialize};

/// The version of [`Message`] this build speaks.
///
/// Raised when a message of the version before would be misread, and not for a new kind of request, which an older omotty refuses by itself.
const VERSION: u32 = 1;

/// The longest message accepted, in bytes.
pub const LONGEST: usize = 64 * 1024;

#[derive(Serialize, Deserialize)]
struct Message {
    version: u32,
    /// The felis session the program runs in, as `FELIS_SESSION_ID` has it.
    session: String,
    request: Request,
}

/// What a program asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    /// A page next to the terminal.
    OpenPage {
        /// An http or https address.
        url: String,
    },
    /// Another terminal next to it.
    OpenTerminal {
        /// The absolute path of the directory its shell starts in.
        directory: String,
    },
    /// Another terminal next to it that runs a command.
    RunCommand {
        /// The absolute path of the directory the command starts in.
        directory: String,
        /// The program and its arguments.
        command: Vec<String>,
    },
}

/// What a window says to a request.
// Without a version, so that a command of any version can read why its message was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    /// It was done.
    Done {
        /// The felis session of the terminal that was opened, as `FELIS_SESSION_ID` has it, or nothing when a page was.
        ///
        /// Missing also from a version of omotty that did not tell it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
    },
    /// No column of this window shows the terminal; another window may have it.
    NotHere,
    /// It was not done.
    Refused {
        /// Why, for the user to read.
        reason: String,
    },
}

impl Answer {
    /// The answer that it was done, which opened a terminal showing `session` if any.
    pub fn done(session: Option<u128>) -> Self {
        Self::Done {
            session: session.map(session_text),
        }
    }

    /// A refusal for `reason`.
    pub fn refused(reason: impl Into<String>) -> Self {
        Self::Refused {
            reason: reason.into(),
        }
    }
}

/// The line that asks for `request` from the terminal of `session`.
///
/// # Errors
/// Fails when the line would be longer than a window accepts.
pub fn encode(session: &str, request: Request) -> anyhow::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(&Message {
        version: VERSION,
        session: session.to_owned(),
        request,
    })?;
    line.push(b'\n');
    anyhow::ensure!(line.len() <= LONGEST, "the request is too long");
    Ok(line)
}

/// The session and the request in `line`.
///
/// # Errors
/// Fails with what to tell the program when the line is not a message of this version.
pub fn decode(line: &[u8]) -> Result<(u128, Request), String> {
    #[derive(Deserialize)]
    struct Versioned {
        version: u32,
    }
    if line.len() > LONGEST {
        return Err("the request is too long".to_owned());
    }
    let malformed = |err: serde_json::Error| format!("the request cannot be read: {err}");
    // Read by itself first, because the rest of a message of another version may not look like this one's.
    let Versioned { version } = serde_json::from_slice(line).map_err(malformed)?;
    if version != VERSION {
        return Err(format!(
            "the request is of version {version} and this omotty speaks version {VERSION}; use the omotty command of the version that runs the window"
        ));
    }
    let Message {
        session, request, ..
    } = serde_json::from_slice(line).map_err(malformed)?;
    let session = session_id(&session).ok_or("the request names no terminal")?;
    Ok((session, request))
}

/// The felis session `text` names in hexadecimal, or `None` when it names none.
pub fn session_id(text: &str) -> Option<u128> {
    u128::from_str_radix(text, 16).ok()
}

/// The name of `session` in hexadecimal, as `FELIS_SESSION_ID` has it.
pub fn session_text(session: u128) -> String {
    format!("{session:032x}")
}

/// The address in `text`, or `None` when it is not one a page may be opened at.
pub fn web_address(text: &str) -> Option<Url> {
    Url::parse(text).ok().filter(is_web)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Request {
        Request::OpenPage {
            url: "https://example.test/".to_owned(),
        }
    }

    #[test]
    fn every_request_arrives_as_it_was_sent() {
        for request in [
            page(),
            Request::OpenTerminal {
                directory: "/srv/作業 1".to_owned(),
            },
            Request::RunCommand {
                directory: "/srv".to_owned(),
                command: vec!["printf".to_owned(), "a\nb".to_owned()],
            },
        ] {
            let line = encode("00ff", request.clone()).unwrap();
            assert_eq!(line.iter().filter(|&&byte| byte == b'\n').count(), 1);
            assert_eq!(decode(&line), Ok((255, request)));
        }
    }

    #[test]
    fn a_request_looks_the_same_to_every_build() {
        assert_eq!(
            String::from_utf8(encode("ff", page()).unwrap()).unwrap(),
            "{\"version\":1,\"session\":\"ff\",\"request\":{\"kind\":\"open_page\",\"url\":\"https://example.test/\"}}\n"
        );
    }

    #[test]
    fn a_session_is_told_as_felis_writes_it() {
        assert_eq!(
            serde_json::to_string(&Answer::done(Some(255))).unwrap(),
            r#"{"answer":"done","session":"000000000000000000000000000000ff"}"#
        );
        assert_eq!(
            serde_json::to_string(&Answer::done(None)).unwrap(),
            r#"{"answer":"done"}"#
        );
    }

    #[test]
    fn an_omotty_that_knows_nothing_of_sessions_in_answers_and_this_one_understand_each_other() {
        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(tag = "answer", rename_all = "snake_case")]
        enum Before {
            Done,
        }
        let now = serde_json::to_string(&Answer::done(Some(255))).unwrap();
        assert_eq!(serde_json::from_str::<Before>(&now).unwrap(), Before::Done);
        let before = serde_json::to_string(&Before::Done).unwrap();
        assert_eq!(
            serde_json::from_str::<Answer>(&before).unwrap(),
            Answer::done(None)
        );
    }

    #[test]
    fn a_request_of_another_version_is_refused_by_its_version_whatever_else_it_holds() {
        let refused = decode(br#"{"version":2,"terminal":7}"#).unwrap_err();
        assert!(refused.contains("version 2"), "{refused}");
    }

    #[test]
    fn what_is_no_request_is_refused() {
        for line in [
            "",
            "GET / HTTP/1.1",
            r#"{"session":"ff"}"#,
            r#"{"version":1,"session":"ff"}"#,
            r#"{"version":1,"session":"ff","request":{"kind":"format_disk"}}"#,
            r#"{"version":1,"session":"mine","request":{"kind":"open_page","url":"https://example.test/"}}"#,
        ] {
            assert!(decode(line.as_bytes()).is_err(), "{line}");
        }
    }

    #[test]
    fn a_request_that_is_too_long_is_neither_sent_nor_read() {
        let long = Request::OpenPage {
            url: format!("https://example.test/{}", "a".repeat(LONGEST)),
        };
        assert!(encode("ff", long).is_err());
        assert!(decode(&vec![b' '; LONGEST + 1]).is_err());
    }

    #[test]
    fn only_web_addresses_are_opened_as_pages() {
        assert!(web_address("http://localhost:3000/a?b").is_some());
        for text in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "about:blank",
            "src",
            "",
        ] {
            assert_eq!(web_address(text), None, "{text}");
        }
    }
}
