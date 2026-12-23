//! The notifications that programs in every session on the local daemon send, delivered to the event loop.

use std::sync::Arc;
use std::time::Instant;

use felis_protocol::messages::{NotifyToClientMsg, ObserverKind};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;

use crate::dial::Dial;
use crate::feed::keep_following;
use crate::observer::Observer;

/// Follows the notifications programs send with OSC 9, 99 and 777 in every session on the local daemon, on `runtime`.
///
/// `events` receives each as [`AppEvent::ProgramNotified`], and none that was sent before the feed began or while it was broken.
// The daemon keeps the last one of each session, which is left alone because it does not say whether the user has seen it.
pub fn watch(runtime: &tokio::runtime::Handle, events: Arc<dyn EventSink>) {
    runtime.spawn(async move {
        // Not shown on screen, as the program status comes from the same daemon and the dashboard says when that is missing.
        let broken = |err| eprintln!("omotty: the notification feed broke: {err:#}");
        keep_following(|dial| follow(dial, Arc::clone(&events)), broken).await;
    });
}

/// Hands every notification to `events` until the feed breaks, returning `Ok` only once `events` takes no more.
async fn follow(dial: Dial, events: Arc<dyn EventSink>) -> anyhow::Result<()> {
    let mut observer =
        Observer::subscribe(dial, ObserverKind::Notification, "notification feed").await?;
    loop {
        let NotifyToClientMsg::Event {
            session_id,
            notification,
            ..
        } = observer.next().await?
        else {
            continue;
        };
        let notified = AppEvent::ProgramNotified {
            session: session_id,
            title: notification.title,
            body: notification.body,
            at: Instant::now(),
        };
        if events.send(notified).is_err() {
            return Ok(());
        }
    }
}
