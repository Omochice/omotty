//! Connecting to the local daemon, whether or not one is running.

use std::path::Path;

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{
    Carrier, CarrierConnection, Offer, RemoteSpawn, connect_carrier, connect_or_spawn_daemon,
};

/// How the daemon is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dial {
    /// Starting a daemon when none is listening.
    OrSpawn,
    /// Only when one is listening.
    // A daemon the user stopped is not brought back by what merely misses it.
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
