//! The program status of every session on the local daemon, delivered to the event loop.

use std::sync::Arc;
use std::time::Instant;

use anyhow::Context as _;
use felis_client_core::Offer;
use felis_protocol::messages::{NotifyToClientMsg, ObserverKind, ProgramStatusRecord};
use omotty_core::domain::program_status::{Record, StatusEvent};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;

use crate::dial::Dial;
use crate::feed::keep_following;
use crate::observer::Observer;

/// Follows the program status of every session on the local daemon, on `runtime`.
///
/// `events` receives each change as [`AppEvent::Status`], with a [`StatusEvent::Unavailable`] when the feed breaks and a [`StatusEvent::Available`] once it goes on.
pub fn watch(runtime: &tokio::runtime::Handle, events: Arc<dyn EventSink>) {
    runtime.spawn(async move {
        keep_following(
            |dial| follow(dial, Arc::clone(&events)),
            |err| {
                let reason = format!("{err:#}");
                let _ = events.send(AppEvent::Status(StatusEvent::Unavailable(reason)));
            },
        )
        .await;
    });
}

/// Hands every change to `events` until the feed breaks, returning `Ok` only once `events` takes no more.
async fn follow(dial: Dial, events: Arc<dyn EventSink>) -> anyhow::Result<()> {
    let mut observer =
        Observer::subscribe(dial, ObserverKind::ProgramStatus, "status feed").await?;
    // The feed tells of changes only, so a second connection reads what the sessions held before.
    let mut ops = dial.connect(Offer::ops()).await?;
    // Listed only after subscribing, so that a report made in between is not lost.
    let held = ops
        .list_sessions()
        .await
        .context("list the sessions")?
        .into_iter()
        .map(|info| {
            let records = info.program_status.into_iter().map(record).collect();
            (info.id, records)
        })
        .collect();
    drop(ops);
    let available = StatusEvent::Available {
        held,
        at: Instant::now(),
    };
    if events.send(AppEvent::Status(available)).is_err() {
        return Ok(());
    }
    loop {
        let NotifyToClientMsg::ProgramStatus {
            session_id,
            records,
        } = observer.next().await?
        else {
            continue;
        };
        let changed = StatusEvent::Changed {
            session: session_id,
            records: records.into_iter().map(record).collect(),
            at: Instant::now(),
        };
        if events.send(AppEvent::Status(changed)).is_err() {
            return Ok(());
        }
    }
}

fn record(record: ProgramStatusRecord) -> Record {
    Record {
        id: record.id,
        state: record.state,
        kind: record.kind,
        progress: record.progress,
        app: record.app,
        title: record.title,
        msg: record.msg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wire_record_keeps_what_its_program_said() {
        let wire = ProgramStatusRecord {
            id: "build".to_owned(),
            state: "blocked".to_owned(),
            kind: Some("permission".to_owned()),
            progress: Some(40),
            app: Some("cargo".to_owned()),
            title: Some("test".to_owned()),
            msg: Some("run it?".to_owned()),
        };
        assert_eq!(
            record(wire),
            Record {
                id: "build".to_owned(),
                state: "blocked".to_owned(),
                kind: Some("permission".to_owned()),
                progress: Some(40),
                app: Some("cargo".to_owned()),
                title: Some("test".to_owned()),
                msg: Some("run it?".to_owned()),
            }
        );
    }
}
