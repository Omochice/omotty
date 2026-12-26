//! The command's end of the socket: puts a request to the window that shows the terminal it runs in.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context as _;
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader,
};
use tokio::net::UnixStream;

use crate::request::sockets::{own_uid, places};
pub use crate::request::wire::Request;
use crate::request::wire::{Answer, LONGEST, encode, session_id};

/// How long a window may take to answer.
// Longer than a window gives a program, so that its refusal is what the user reads.
const PATIENCE: Duration = Duration::from_secs(8);

/// What became of a request.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// A window did what was asked.
    Done {
        /// The felis session of the terminal that was opened, as far as the window told of one.
        session: Option<u128>,
    },
    /// The window that shows the terminal did not, for the reason given.
    Refused(String),
    /// No running window shows the terminal.
    NobodyThere,
}

/// Puts `request` to the window that shows the terminal of `session`, among those listening under `directory`.
///
/// # Errors
/// Fails when the request cannot be sent, or when no window takes it and something that listens there does not answer as a window does.
pub async fn ask(directory: &Path, session: &str, request: Request) -> anyhow::Result<Asked> {
    let line = encode(session, request)?;
    first_to_know(places(directory).map(|place| put(place, &line))).await
}

/// What the first of `answers` says that comes from the window asked for, each being waited for in turn.
///
/// # Errors
/// Fails with the first answer that could not be had, when no other window is the one asked for.
async fn first_to_know(
    answers: impl Iterator<Item = impl Future<Output = anyhow::Result<Answer>>>,
) -> anyhow::Result<Asked> {
    // Kept until the others are asked, so that a window that hangs does not keep the terminals of every other from being served.
    let mut failed = None;
    for answer in answers {
        match answer.await {
            Ok(Answer::Done { session }) => {
                let session = session.as_deref().and_then(session_id);
                return Ok(Asked::Done { session });
            }
            Ok(Answer::Refused { reason }) => return Ok(Asked::Refused(reason)),
            Ok(Answer::NotHere) => {}
            Err(err) => failed = failed.or(Some(err)),
        }
    }
    failed.map_or(Ok(Asked::NobodyThere), Err)
}

/// Sends `line` to whatever listens at `place` and reads the answer, which is [`Answer::NotHere`] where nothing listens.
async fn put(place: PathBuf, line: &[u8]) -> anyhow::Result<Answer> {
    let stream = match UnixStream::connect(&place).await {
        Ok(stream) => stream,
        Err(err) if nobody_listens(&err) => return Ok(Answer::NotHere),
        Err(err) => return Err(err).with_context(|| format!("reach {}", place.display())),
    };
    // Someone else may own the directory while no window keeps it, and an address can carry a secret.
    let peer = stream.peer_cred().context("ask who listens")?;
    anyhow::ensure!(
        peer.uid() == own_uid(),
        "{} belongs to another user",
        place.display()
    );
    tokio::time::timeout(PATIENCE, exchange(stream, line))
        .await
        .context("omotty did not answer in time")?
}

fn nobody_listens(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    )
}

async fn exchange(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    line: &[u8],
) -> anyhow::Result<Answer> {
    let mut stream = BufReader::new(stream);
    stream.write_all(line).await.context("send the request")?;
    stream.flush().await.context("send the request")?;
    let mut answer = Vec::new();
    stream
        .take(LONGEST as u64)
        .read_until(b'\n', &mut answer)
        .await
        .context("read the answer")?;
    serde_json::from_slice(&answer).context("read the answer")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_answer_to_a_request_is_read_back() {
        let (program, mut window) = tokio::io::duplex(1024);
        window
            .write_all(b"{\"answer\":\"refused\",\"reason\":\"no\"}\n")
            .await
            .unwrap();
        let answer = exchange(program, b"please\n").await.unwrap();
        assert_eq!(answer, Answer::refused("no"));
        let mut sent = [0; 7];
        window.read_exact(&mut sent).await.unwrap();
        assert_eq!(&sent, b"please\n");
    }

    #[tokio::test]
    async fn a_window_that_closes_without_an_answer_is_an_error() {
        let (program, mut window) = tokio::io::duplex(1024);
        window.shutdown().await.unwrap();
        assert!(exchange(program, b"please\n").await.is_err());
    }

    #[tokio::test]
    async fn a_window_that_does_not_answer_keeps_no_other_from_being_asked() {
        let hangs = || Err(anyhow::anyhow!("no answer"));
        let asked = |answers: Vec<anyhow::Result<Answer>>| {
            first_to_know(answers.into_iter().map(std::future::ready))
        };
        let answers = vec![hangs(), Ok(Answer::NotHere), Ok(Answer::done(None))];
        assert_eq!(asked(answers).await.unwrap(), Asked::Done { session: None });
        let answers = vec![hangs(), Ok(Answer::NotHere)];
        assert_eq!(asked(answers).await.unwrap_err().to_string(), "no answer");
    }

    #[tokio::test]
    async fn only_what_can_be_a_session_is_taken_for_one() {
        let told = |session: &str| Answer::Done {
            session: Some(session.to_owned()),
        };
        for (answer, session) in [
            (Answer::done(Some(255)), Some(255)),
            (told("ff"), Some(255)),
            (told("the session"), None),
            (told(""), None),
        ] {
            let answers = std::iter::once(std::future::ready(Ok(answer)));
            assert_eq!(
                first_to_know(answers).await.unwrap(),
                Asked::Done { session }
            );
        }
    }

    #[tokio::test]
    async fn without_a_window_nobody_is_there() {
        let request = Request::OpenPage {
            url: "https://example.test/".to_owned(),
        };
        let asked = ask(Path::new("/no/such/directory"), "ff", request).await;
        assert_eq!(asked.unwrap(), Asked::NobodyThere);
    }
}
