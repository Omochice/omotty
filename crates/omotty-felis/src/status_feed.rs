//! The program status of every session on the local daemon, delivered to the event loop.

use std::sync::Arc;

use anyhow::Context as _;
use felis_client_core::Offer;
use felis_protocol::messages::{
    ConnToClientMsg, NotifyToClientMsg, ObserverKind, ProgramStatusRecord,
};
use felis_transport::{Delivery, Incoming};
use omotty_core::domain::program_status::{Record, StatusEvent};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;

use crate::dial::Dial;
use crate::feed::keep_following;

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
    let mut conn = dial.connect(Offer::observer()).await?;
    // The feed tells of changes only, so a second connection reads what the sessions held before.
    let mut ops = dial.connect(Offer::ops()).await?;
    conn.subscribe_observer(None, vec![ObserverKind::ProgramStatus])
        .await
        .context("subscribe to program status")?;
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
    if events
        .send(AppEvent::Status(StatusEvent::Available { held }))
        .is_err()
    {
        return Ok(());
    }
    // Read through the connection rather than its raw reader, because a frame parked during the subscribe must come first.
    while let Some(frame) = conn.next_frame().await.context("read the status feed")? {
        let payload = match conn.driver.classify(&frame)? {
            Incoming::Payload(payload) => payload,
            Incoming::Control(ConnToClientMsg::End { .. }) => {
                anyhow::bail!("the daemon ended the status feed")
            }
            Incoming::Control(ConnToClientMsg::Error { detail, .. }) => {
                anyhow::bail!("the daemon ended the status feed: {detail}")
            }
            Incoming::Control(_) | Incoming::CancelIgnored { .. } => continue,
        };
        let Delivery::Deliver(delivered) = conn.driver.decode::<NotifyToClientMsg>(&payload)?
        else {
            continue;
        };
        if let NotifyToClientMsg::ProgramStatus {
            session_id,
            records,
        } = delivered.msg
        {
            let changed = StatusEvent::Changed {
                session: session_id,
                records: records.into_iter().map(record).collect(),
            };
            if events.send(AppEvent::Status(changed)).is_err() {
                return Ok(());
            }
        }
    }
    anyhow::bail!("the daemon closed the status feed without ending it")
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
