//! The program status of every session on the local daemon, delivered to the event loop.

use std::sync::Arc;

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{Offer, connect_or_spawn_daemon};
use felis_protocol::messages::{
    ConnToClientMsg, NotifyToClientMsg, ObserverKind, ProgramStatusRecord,
};
use felis_transport::{Delivery, Incoming};
use omotty_core::domain::program_status::{Record, StatusEvent};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;

/// Follows the program status of every session on the local daemon, on `runtime`.
///
/// `events` receives what the sessions report already as [`StatusEvent::Available`], then each change as [`AppEvent::Status`], and an [`StatusEvent::Unavailable`] last when the feed ends.
pub fn watch(runtime: &tokio::runtime::Handle, events: Arc<dyn EventSink>) {
    runtime.spawn(async move {
        let reason = match run(&*events).await {
            Ok(()) => "the daemon ended the status feed".to_owned(),
            Err(err) => format!("{err:#}"),
        };
        let _ = events.send(AppEvent::Status(StatusEvent::Unavailable(reason)));
    });
}

async fn run(events: &dyn EventSink) -> anyhow::Result<()> {
    let socket = resolve_local_socket(None).context("resolve the daemon socket")?;
    let mut conn = connect_or_spawn_daemon(&socket, Offer::observer())
        .await
        .with_context(|| format!("connect to {}", socket.display()))?;
    // The feed tells of changes only, so a second connection reads what the sessions held before.
    let mut ops = connect_or_spawn_daemon(&socket, Offer::ops())
        .await
        .with_context(|| format!("connect to {}", socket.display()))?;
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
            Incoming::Control(ConnToClientMsg::End { .. }) => return Ok(()),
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
        app: record.app,
        title: record.title,
        msg: record.msg,
    }
}
