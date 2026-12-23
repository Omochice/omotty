//! The window's end of the socket: reads what programs ask for and hands it to the app.

use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use omotty_core::port::column_request::{self, ColumnRequest, Reply, Wanted};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::{Command, Start};
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader,
};
use tokio::sync::{Semaphore, oneshot};

use crate::request::sockets::own_uid;
use crate::request::wire::{Answer, LONGEST, Request, decode, web_address};

/// How many programs are listened to at a time; the others wait for their turn.
const MOST_AT_ONCE: usize = 8;

/// How long one program may take from connecting to having read its answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long to wait after failing to take a connection, such as when the process has too many files open.
const PAUSE: Duration = Duration::from_secs(1);

/// Answers the programs that connect to `listener`, on `runtime`, with what the app behind `events` says.
///
/// # Errors
/// Fails when `listener` cannot be used on `runtime`.
pub fn serve(
    runtime: &tokio::runtime::Handle,
    listener: UnixListener,
    events: Arc<dyn EventSink>,
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    let _inside = runtime.enter();
    let listener = tokio::net::UnixListener::from_std(listener)?;
    runtime.spawn(async move {
        let turns = Arc::new(Semaphore::new(MOST_AT_ONCE));
        loop {
            let Ok(turn) = Arc::clone(&turns).acquire_owned().await else {
                return;
            };
            let stream = match listener.accept().await {
                Ok((stream, _)) => stream,
                Err(err) => {
                    eprintln!("omotty: listen to programs: {err}");
                    tokio::time::sleep(PAUSE).await;
                    continue;
                }
            };
            // The directory keeps other users out already; root could still come in, and has no terminal here.
            if !stream.peer_cred().is_ok_and(|peer| peer.uid() == own_uid()) {
                continue;
            }
            let events = Arc::clone(&events);
            tokio::spawn(async move {
                let _turn = turn;
                let _ = tokio::time::timeout(PATIENCE, converse(stream, &*events)).await;
            });
        }
    });
    Ok(())
}

/// Reads one request from `stream` and writes the answer to it.
async fn converse(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    events: &dyn EventSink,
) -> std::io::Result<()> {
    let mut stream = BufReader::new(stream);
    let mut line = Vec::new();
    // One byte more than allowed, which is enough to tell that a request is too long.
    (&mut stream)
        .take(LONGEST as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    // Another omotty that starts connects only to see whether someone listens here.
    if line.is_empty() {
        return Ok(());
    }
    let answer = answer(&line, events).await.unwrap_or_else(Answer::refused);
    let mut line = serde_json::to_vec(&answer)?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    stream.flush().await
}

/// What the app says to the request in `line`, or why it was not put to the app.
async fn answer(line: &[u8], events: &dyn EventSink) -> Result<Answer, String> {
    let closing = || "omotty is closing".to_owned();
    let (asker, request) = decode(line)?;
    let wanted = wanted(request).await?;
    let (answer, answered) = oneshot::channel();
    events
        .send(AppEvent::ColumnRequested(ColumnRequest {
            asker,
            wanted,
            reply: Reply::new(move |said| {
                let _ = answer.send(said);
            }),
        }))
        .map_err(|_| closing())?;
    match answered.await.map_err(|_| closing())? {
        column_request::Answer::Opened => Ok(Answer::Done),
        column_request::Answer::NotHere => Ok(Answer::NotHere),
        column_request::Answer::TooMany => {
            Err("programs have as many columns open as they may; close some of them".to_owned())
        }
        column_request::Answer::Failed(reason) => {
            Err(format!("omotty could not open it: {reason}"))
        }
    }
}

/// What `request` asks for, checked here as well as in the command because anything can write to the socket.
async fn wanted(request: Request) -> Result<Wanted, String> {
    Ok(match request {
        Request::OpenPage { url } => Wanted::Page(
            web_address(&url).ok_or("only http and https addresses are opened as pages")?,
        ),
        Request::OpenTerminal { directory } => Wanted::Terminal(Start::Create {
            cwd: Some(existing(directory).await?),
        }),
        Request::RunCommand { directory, command } => {
            let mut words = command.into_iter();
            let program = words
                .next()
                .filter(|program| !program.is_empty())
                .ok_or("there is no command to run")?;
            Wanted::Terminal(Start::Run {
                cwd: existing(directory).await?,
                command: Command {
                    program,
                    args: words.collect(),
                },
            })
        }
    })
}

/// `directory` as a path, once it is known to be a directory here.
async fn existing(directory: String) -> Result<PathBuf, String> {
    let path = PathBuf::from(directory);
    let found = path.is_absolute()
        && tokio::fs::metadata(&path)
            .await
            .is_ok_and(|found| found.is_dir());
    if found {
        Ok(path)
    } else {
        Err(format!("{} is no directory", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use omotty_core::port::event_sink::Disconnected;

    use super::*;
    use crate::request::wire::encode;

    /// An app that keeps what it was asked for and cannot answer, as a [`Reply`] is the core's to use.
    #[derive(Default)]
    struct Asked(Mutex<Vec<(u128, Wanted)>>);

    impl EventSink for Asked {
        fn send(&self, event: AppEvent) -> Result<(), Disconnected> {
            let AppEvent::ColumnRequested(ColumnRequest { asker, wanted, .. }) = event else {
                panic!("only requests are sent");
            };
            self.0.lock().unwrap().push((asker, wanted));
            Ok(())
        }
    }

    /// What is written back for `line`, and what reached the app.
    async fn exchange(line: &[u8]) -> (String, Vec<(u128, Wanted)>) {
        let app = Asked::default();
        let (mut program, window) = tokio::io::duplex(2 * LONGEST);
        program.write_all(line).await.unwrap();
        program.shutdown().await.unwrap();
        converse(window, &app).await.unwrap();
        let mut answer = String::new();
        program.read_to_string(&mut answer).await.unwrap();
        (answer, app.0.into_inner().unwrap())
    }

    async fn asked(request: Request) -> (String, Vec<(u128, Wanted)>) {
        exchange(&encode("ff", request).unwrap()).await
    }

    #[tokio::test]
    async fn a_page_reaches_the_app_with_the_terminal_that_asks() {
        let url = "https://example.test/".to_owned();
        let (_, wanted) = asked(Request::OpenPage { url: url.clone() }).await;
        assert_eq!(wanted, vec![(255, Wanted::Page(url.parse().unwrap()))]);
    }

    #[tokio::test]
    async fn a_command_reaches_the_app_word_by_word() {
        let (_, wanted) = asked(Request::RunCommand {
            directory: "/".to_owned(),
            command: vec!["echo".to_owned(), "a b".to_owned(), "$HOME".to_owned()],
        })
        .await;
        let start = Start::Run {
            cwd: PathBuf::from("/"),
            command: Command {
                program: "echo".to_owned(),
                args: vec!["a b".to_owned(), "$HOME".to_owned()],
            },
        };
        assert_eq!(wanted, vec![(255, Wanted::Terminal(start))]);
    }

    #[tokio::test]
    async fn an_app_that_ends_before_it_answers_leaves_a_refusal() {
        let (answer, _) = asked(Request::OpenTerminal {
            directory: "/".to_owned(),
        })
        .await;
        assert_eq!(
            answer,
            "{\"answer\":\"refused\",\"reason\":\"omotty is closing\"}\n"
        );
    }

    #[tokio::test]
    async fn what_may_not_be_opened_is_refused_without_reaching_the_app() {
        for request in [
            Request::OpenPage {
                url: "file:///etc/passwd".to_owned(),
            },
            Request::OpenTerminal {
                directory: "/no/such/directory".to_owned(),
            },
            Request::OpenTerminal {
                directory: ".".to_owned(),
            },
            Request::RunCommand {
                directory: "/".to_owned(),
                command: vec![],
            },
            Request::RunCommand {
                directory: "/".to_owned(),
                command: vec![String::new()],
            },
        ] {
            let (answer, wanted) = asked(request.clone()).await;
            assert!(answer.contains("refused"), "{request:?}: {answer}");
            assert!(wanted.is_empty(), "{request:?}");
        }
    }

    #[tokio::test]
    async fn an_endless_request_is_refused_without_reading_on() {
        let (answer, wanted) = exchange(&vec![b'a'; LONGEST + 100]).await;
        assert!(answer.contains("too long"), "{answer}");
        assert!(wanted.is_empty());
    }

    #[tokio::test]
    async fn a_connection_that_says_nothing_gets_no_answer() {
        assert_eq!(exchange(b"").await, (String::new(), vec![]));
    }
}
