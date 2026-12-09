//! A running [`Host`]: what it tells embedders, and how it stops.

use std::sync::Arc;

use zaun_community_protocol::ids::HostId;
use zaun_community_protocol::keys::PublicKey;

use super::start::Host;
use crate::runtime::LocalLink;

/// Closes a running [`Host`]'s SimpleX client from another thread, so that [`Host::wait`]
/// returns and shuts the host down: how a self-update stops the host it replaces (ADR-0021).
#[derive(Debug, Clone)]
pub struct HostCloser(Arc<crate::transport::SimplexTransport>);

impl HostCloser {
    /// Closes the client (idempotent).
    pub fn close(&self) {
        self.0.close();
    }
}

impl Host {
    /// A [`HostCloser`] for this host.
    #[must_use]
    pub fn closer(&self) -> HostCloser {
        HostCloser(Arc::clone(&self.transport))
    }

    /// The SimpleX address members and owners connect to. Share it deliberately; the host
    /// never logs it.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The host id (`SHA3-256` of the host public key), for owners creating a delegation.
    #[must_use]
    pub const fn host_id(&self) -> HostId {
        self.host_id
    }

    /// The host's composite public key, for owners creating a delegation.
    #[must_use]
    pub const fn public_key(&self) -> &PublicKey {
        &self.public_key
    }

    /// The link a local transport (the hosted-bot runtime, ADR-0019) uses: `bot:` connections
    /// feed the engine through it and get their output on it, never over SimpleX. `None`
    /// after [`Host::shutdown`].
    #[must_use]
    pub fn local_link(&self) -> Option<LocalLink> {
        if self.stopped {
            return None;
        }
        self.pipeline.local_link()
    }

    /// Hosted bots' recent log lines, while bots run.
    #[must_use]
    pub fn bot_logs(&self) -> Option<Arc<crate::bots::BotLogs>> {
        self.bots.as_ref().map(crate::bots::Bots::logs)
    }

    /// The engine's admin queue, for the operator's bot commands (`zaun-host bot …`). `None`
    /// after [`Host::shutdown`].
    #[must_use]
    pub fn bot_admin(&self) -> Option<crossbeam_channel::Sender<crate::runtime::AdminJob>> {
        if self.stopped {
            return None;
        }
        self.pipeline.admin()
    }

    /// Blocks until the SimpleX client stops on its own (its engine exited), then shuts down.
    pub fn wait(&mut self) {
        self.pipeline.join_reader();
        self.shutdown();
    }

    /// Stops cleanly: the engine finishes the event in hand, every effect already produced is
    /// handed to the client, then the client closes and saves its store. Idempotent. Events
    /// still queued are not processed; members retry them (request ids, cursors).
    pub fn shutdown(&mut self) {
        if std::mem::replace(&mut self.stopped, true) {
            return;
        }
        // Bots first: their calls go through the engine, which stops next.
        drop(self.bots.take());
        self.pipeline.stop_engine();
        self.transport.close();
        self.pipeline.join_reader();
        self.log.info(format_args!("host stopped"));
    }

    /// [`Host::shutdown`], consuming the host.
    pub fn stop(mut self) {
        self.shutdown();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.shutdown();
    }
}
