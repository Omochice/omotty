//! A connection on which the daemon tells what happens to its sessions.

use anyhow::Context as _;
use felis_client_core::{CarrierConnection, Offer};
use felis_protocol::messages::{ConnToClientMsg, NotifyToClientMsg, ObserverKind};
use felis_transport::{Delivery, Incoming};

use crate::dial::Dial;

/// What the daemon tells of one kind, about every session it has.
pub(crate) struct Observer {
    conn: CarrierConnection,
    feed: &'static str,
}

impl Observer {
    /// Has the daemon tell of `kind`, with `feed` naming that in errors.
    ///
    /// Whatever happens once this has returned is told.
    ///
    /// # Errors
    /// Fails when the daemon cannot be reached or does not take the subscription.
    pub(crate) async fn subscribe(
        dial: Dial,
        kind: ObserverKind,
        feed: &'static str,
    ) -> anyhow::Result<Self> {
        let mut conn = dial.connect(Offer::observer()).await?;
        conn.subscribe_observer(None, vec![kind])
            .await
            .with_context(|| format!("subscribe to the {feed}"))?;
        let mut observer = Self { conn, feed };
        // Not taken for granted once it is written, because the daemon may answer what is asked over another connection before it gets to it.
        match observer.next().await? {
            NotifyToClientMsg::Subscribed { .. } => Ok(observer),
            _ => anyhow::bail!("the daemon did not confirm the {feed}"),
        }
    }

    /// Waits for what the daemon tells next.
    ///
    /// # Errors
    /// Fails once the daemon tells no more, for whatever reason.
    // Asked for one at a time rather than handing each to a closure, because a feed may await something of its own before it takes the next.
    pub(crate) async fn next(&mut self) -> anyhow::Result<NotifyToClientMsg> {
        let Self { conn, feed } = self;
        // Read through the connection rather than its raw reader, because a frame parked during the subscribe must come first.
        while let Some(frame) = conn
            .next_frame()
            .await
            .with_context(|| format!("read the {feed}"))?
        {
            let payload = match conn.driver.classify(&frame)? {
                Incoming::Payload(payload) => payload,
                Incoming::Control(ConnToClientMsg::End { .. }) => {
                    anyhow::bail!("the daemon ended the {feed}")
                }
                Incoming::Control(ConnToClientMsg::Error { detail, .. }) => {
                    anyhow::bail!("the daemon ended the {feed}: {detail}")
                }
                Incoming::Control(_) | Incoming::CancelIgnored { .. } => continue,
            };
            if let Delivery::Deliver(delivered) =
                conn.driver.decode::<NotifyToClientMsg>(&payload)?
            {
                return Ok(delivered.msg);
            }
        }
        anyhow::bail!("the daemon closed the {feed} without ending it")
    }
}
