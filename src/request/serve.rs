//! The window's end of the socket: reads what programs ask for and hands it to the app.

use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// How long after connecting a program is answered at the latest.
// Shorter than a program may take, so that it still gets to read the answer.
const ANSWERED_WITHIN: Duration = Duration::from_secs(4);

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
    let until = Instant::now() + ANSWERED_WITHIN;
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
    let answer = answer(&line, until, events)
        .await
        .unwrap_or_else(Answer::refused);
    let mut line = serde_json::to_vec(&answer)?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    stream.flush().await
}

/// What the app says by `until` to the request in `line`, or why it was not done.
async fn answer(line: &[u8], until: Instant, events: &dyn EventSink) -> Result<Answer, String> {
    let closing = || "omotty is closing".to_owned();
    let (asker, request) = decode(line)?;
    let wanted = wanted(request).await?;
    let (answer, answered) = oneshot::channel();
    events
        .send(AppEvent::ColumnRequested(ColumnRequest {
            asker,
            wanted,
            until,
            reply: Reply::new(move |said| {
                let _ = answer.send(said);
            }),
        }))
        .map_err(|_| closing())?;
    match answered.await.map_err(|_| closing())? {
        column_request::Answer::Opened { session } => Ok(Answer::done(session)),
        column_request::Answer::NotHere => Ok(Answer::NotHere),
        column_request::Answer::TooMany => {
            Err("programs have as many columns open as they may; close some of them".to_owned())
        }
        column_request::Answer::Failed(reason) => {
            Err(format!("omotty could not open it: {reason}"))
        }
        column_request::Answer::Closed => {
            Err("the terminal was closed before its session was known".to_owned())
        }
        column_request::Answer::Starting => {
            Err("the terminal is open, but its session is not known yet".to_owned())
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

    /// An app that keeps what it was asked for and ends before it answers.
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
        let answer = exchange_with(&app, line).await;
        (answer, app.0.into_inner().unwrap())
    }

    /// What is written back for `line` with `app` behind the window.
    async fn exchange_with(app: &dyn EventSink, line: &[u8]) -> String {
        let (mut program, window) = tokio::io::duplex(2 * LONGEST);
        program.write_all(line).await.unwrap();
        program.shutdown().await.unwrap();
        converse(window, app).await.unwrap();
        let mut answer = String::new();
        program.read_to_string(&mut answer).await.unwrap();
        answer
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

    /// An app that answers every request with what it holds, and keeps until when the last program waits.
    struct Answering(column_request::Answer, Mutex<Option<Instant>>);

    impl EventSink for Answering {
        fn send(&self, event: AppEvent) -> Result<(), Disconnected> {
            let AppEvent::ColumnRequested(ColumnRequest { until, reply, .. }) = event else {
                panic!("only requests are sent");
            };
            *self.1.lock().unwrap() = Some(until);
            reply.send(self.0.clone());
            Ok(())
        }
    }

    /// What is written back to a program that asks for a terminal when the app says `said`, and until when the app may say it.
    async fn told(said: column_request::Answer) -> (String, Instant) {
        let app = Answering(said, Mutex::default());
        let request = Request::OpenTerminal {
            directory: "/".to_owned(),
        };
        let answer = exchange_with(&app, &encode("ff", request).unwrap()).await;
        (answer, app.1.into_inner().unwrap().unwrap())
    }

    #[tokio::test]
    async fn a_program_is_told_the_session_of_the_terminal_that_opened() {
        for (session, line) in [
            (
                Some(255),
                "{\"answer\":\"done\",\"session\":\"000000000000000000000000000000ff\"}\n",
            ),
            (None, "{\"answer\":\"done\"}\n"),
        ] {
            let (answer, _) = told(column_request::Answer::Opened { session }).await;
            assert_eq!(answer, line);
        }
    }

    #[tokio::test]
    async fn a_program_is_told_why_there_is_no_terminal_for_it() {
        use column_request::Answer::{Closed, Failed, NotHere, Starting, TooMany};
        for (said, kind, why) in [
            (NotHere, "not_here", ""),
            (TooMany, "refused", "as many columns open as they may"),
            (
                Failed("no such command".to_owned()),
                "refused",
                "no such command",
            ),
            (Closed, "refused", "closed"),
            (Starting, "refused", "the terminal is open, but"),
        ] {
            let (answer, _) = told(said.clone()).await;
            let kind = format!("{{\"answer\":\"{kind}\"");
            assert!(answer.starts_with(&kind), "{said:?}: {answer}");
            assert!(answer.contains(why), "{said:?}: {answer}");
        }
    }

    #[tokio::test]
    async fn the_app_is_to_answer_before_the_program_is_hung_up_on() {
        let connected = Instant::now();
        let (_, until) = told(column_request::Answer::Starting).await;
        assert!(until < connected + PATIENCE);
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
