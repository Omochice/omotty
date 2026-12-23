//! The OSC 7 cwd of every session on the local daemon, delivered to the event loop.

use std::sync::Arc;

use anyhow::Context as _;
use felis_client_core::Offer;
use felis_protocol::messages::{InfoOutcome, NotifyToClientMsg, ObserverKind, SessionField};
use omotty_core::domain::working_dir::CwdChange;
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;

use crate::dial::Dial;
use crate::feed::keep_following;
use crate::observer::Observer;

/// Follows the OSC 7 cwd of every session on the local daemon, on `runtime`.
///
/// `events` first receives the cwd every session already has as [`AppEvent::Cwd`], then each change, and all of it again after a break of the feed.
pub fn watch(runtime: &tokio::runtime::Handle, events: Arc<dyn EventSink>) {
    runtime.spawn(async move {
        // Not shown on screen, as the program status comes from the same daemon and the dashboard says when that is missing.
        let broken = |err| eprintln!("omotty: the cwd feed broke: {err:#}");
        keep_following(|dial| follow(dial, Arc::clone(&events)), broken).await;
    });
}

/// Hands every cwd to `events` until the feed breaks, returning `Ok` only once `events` takes no more.
async fn follow(dial: Dial, events: Arc<dyn EventSink>) -> anyhow::Result<()> {
    let mut observer =
        Observer::subscribe(dial, ObserverKind::Meta, "feed of session changes").await?;
    // SessionChanged names the field without its value, so a second connection reads the value.
    let mut ops = dial.connect(Offer::ops()).await?;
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
    loop {
        let NotifyToClientMsg::SessionChanged { session_id, fields } = observer.next().await?
        else {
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
}
