//! Keeps the feeds of what every session reports going across breaks of their connections.

use std::path::Path;
use std::time::Duration;

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{
    Carrier, CarrierConnection, Offer, RemoteSpawn, connect_carrier, connect_or_spawn_daemon,
};

/// How long a broken feed waits before it is tried again.
// Even rather than growing, because a try costs one connect to a local socket and the feed is missed on screen until it succeeds.
const RETRY_AFTER: Duration = Duration::from_secs(2);

/// How a feed reaches the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dial {
    /// Starting a daemon when none is listening.
    OrSpawn,
    /// Only when one is listening.
    // A daemon the user stopped is not brought back by a feed that merely misses it.
    OnlyRunning,
}

impl Dial {
    /// A connection to the local daemon with the role in `offer`.
    pub(crate) async fn connect(self, offer: Offer) -> anyhow::Result<CarrierConnection> {
        let socket = resolve_local_socket(None).context("resolve the daemon socket")?;
        self.connect_to(&socket, offer)
            .await
            .with_context(|| format!("connect to {}", socket.display()))
    }

    async fn connect_to(self, socket: &Path, offer: Offer) -> anyhow::Result<CarrierConnection> {
        match self {
            Self::OrSpawn => Ok(connect_or_spawn_daemon(socket, offer).await?),
            Self::OnlyRunning => {
                let carrier = Carrier::Local(socket.into());
                Ok(connect_carrier(carrier, offer, RemoteSpawn::Allow).await?)
            }
        }
    }
}

/// Runs `follow` over and over until it returns `Ok`, handing each break of it to `broken`.
// Not an `AsyncFnMut`, because the compiler cannot tell that the future of one is `Send`, which spawning it asks for.
pub(crate) async fn keep_following<F>(
    mut follow: impl FnMut(Dial) -> F,
    mut broken: impl FnMut(anyhow::Error),
) where
    F: Future<Output = anyhow::Result<()>>,
{
    let mut dial = Dial::OrSpawn;
    while let Err(err) = follow(dial).await {
        broken(err);
        tokio::time::sleep(RETRY_AFTER).await;
        dial = Dial::OnlyRunning;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_broken_feed_is_followed_again_until_nobody_listens() {
        let mut dials = Vec::new();
        let mut breaks = Vec::new();
        keep_following(
            |dial| {
                dials.push(dial);
                let tries = dials.len();
                async move {
                    match tries {
                        3 => Ok(()),
                        _ => anyhow::bail!("break {tries}"),
                    }
                }
            },
            |err| breaks.push(err.to_string()),
        )
        .await;
        assert_eq!(dials, [Dial::OrSpawn, Dial::OnlyRunning, Dial::OnlyRunning]);
        assert_eq!(breaks, ["break 1", "break 2"]);
    }
}
