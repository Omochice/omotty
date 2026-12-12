//! The OSC 7 cwd of every session on the local daemon, delivered to the event loop.

use std::sync::Arc;

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{Offer, connect_or_spawn_daemon};
use felis_protocol::messages::{
    ConnToClientMsg, InfoOutcome, NotifyToClientMsg, ObserverKind, SessionField,
};
use felis_transport::{Delivery, Incoming};
use omotty_core::domain::working_dir::CwdChange;
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;

/// Follows the OSC 7 cwd of every session on the local daemon, on `runtime`.
///
/// `events` first receives the cwd every session already has as [`AppEvent::Cwd`], then each change.
pub fn watch(runtime: &tokio::runtime::Handle, events: Arc<dyn EventSink>) {
    runtime.spawn(async move {
        if let Err(err) = run(&*events).await {
            eprintln!("omotty: the cwd feed ended: {err:#}");
        }
    });
}

async fn run(events: &dyn EventSink) -> anyhow::Result<()> {
    let socket = resolve_local_socket(None).context("resolve the daemon socket")?;
    let mut observer = connect_or_spawn_daemon(&socket, Offer::observer())
        .await
        .with_context(|| format!("connect to {}", socket.display()))?;
    // SessionChanged names the field without its value, so a second connection reads the value.
    let mut ops = connect_or_spawn_daemon(&socket, Offer::ops())
        .await
        .with_context(|| format!("connect to {}", socket.display()))?;
    observer
        .subscribe_observer(None, vec![ObserverKind::Meta])
        .await
        .context("subscribe to session changes")?;
    // Listed only after subscribing, so that a cwd reported in between is not lost.
    for info in ops.list_sessions().await.context("list the sessions")? {
        let change = CwdChange {
            session: info.id,
            cwd: info.cwd,
        };
        if events.send(AppEvent::Cwd(change)).is_err() {
            return Ok(());
        }
    }
    while let Some(frame) = observer
        .next_frame()
        .await
        .context("read the session changes")?
    {
        let payload = match observer.driver.classify(&frame)? {
            Incoming::Payload(payload) => payload,
            Incoming::Control(ConnToClientMsg::End { .. }) => return Ok(()),
            Incoming::Control(ConnToClientMsg::Error { detail, .. }) => {
                anyhow::bail!("the daemon ended the session changes: {detail}")
            }
            Incoming::Control(_) | Incoming::CancelIgnored { .. } => continue,
        };
        let Delivery::Deliver(delivered) = observer.driver.decode::<NotifyToClientMsg>(&payload)?
        else {
            continue;
        };
        let NotifyToClientMsg::SessionChanged { session_id, fields } = delivered.msg else {
            continue;
        };
        if !fields.contains(&SessionField::Cwd) {
            continue;
        }
        let InfoOutcome::Found { session, .. } = ops
            .session_info(format!("{session_id:032x}"))
            .await
            .context("read the session's cwd")?
        else {
            continue;
        };
        let change = CwdChange {
            session: session_id,
            cwd: session.cwd,
        };
        if events.send(AppEvent::Cwd(change)).is_err() {
            return Ok(());
        }
    }
    anyhow::bail!("the daemon closed the session changes without ending them")
}
