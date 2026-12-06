//! Which connections reach the engine: the connection cap on address requests, and the
//! post-quantum gate on every connection.

use std::collections::HashSet;

use crossbeam_channel::Sender;
use zaun_community_engine::transport::Inbound;

use super::refs::transport_ref;
use crate::log::Logger;
use crate::transport::Port;

/// Accepts `request` while the host holds fewer than `max` connections, else rejects it so it
/// does not occupy one of the client's 50 pending slots. The cap is soft: requests accepted
/// before the chat list shows them may overshoot it by the size of a burst.
pub(super) fn admit(port: &impl Port, request: i64, max: usize, log: Logger) {
    let open = port.connections();
    let result = if open < max {
        log.debug(format_args!("accepting request {request} ({open}/{max})"));
        port.accept(request)
    } else {
        log.warn(format_args!(
            "rejecting request {request}: {open} connections, max_connections is {max}"
        ));
        port.reject(request)
    };
    if let Err(e) = result {
        log.warn(format_args!("request {request} not answered: {e}"));
    }
}

/// The post-quantum gate (ADR-0017): the engine hears only of connections whose ratchet has
/// the KEM on in both directions. `simplex-client` reports that state as negotiated, and an
/// address connection has it settled by the time it is announced, since the handshake sends
/// messages both ways. Any other connection is closed, and its frames are dropped.
#[derive(Default)]
pub(super) struct Gate {
    /// Connections the engine knows of (all post-quantum).
    open: HashSet<i64>,
    /// Connections closed for want of post-quantum; their removal is not passed on.
    refused: HashSet<i64>,
}

impl Gate {
    fn refuse(&mut self, port: &impl Port, id: i64, log: Logger) {
        log.warn(format_args!(
            "connection {id}: no post-quantum ratchet in both directions; closing it"
        ));
        self.open.remove(&id);
        if self.refused.insert(id)
            && let Err(e) = port.remove(id)
        {
            log.warn(format_args!("connection {id}: close failed: {e}"));
        }
    }

    /// `Opened` for a new post-quantum connection, after refusing any other.
    pub(super) fn opened(
        &mut self,
        port: &impl Port,
        id: i64,
        pq: bool,
        log: Logger,
    ) -> Option<Inbound> {
        if !pq {
            self.refuse(port, id, log);
            return None;
        }
        self.refused.remove(&id);
        self.open.insert(id);
        Some(Inbound::Opened(transport_ref(id)))
    }

    /// `Closed` when an open connection lost post-quantum (it is closed too).
    pub(super) fn changed(
        &mut self,
        port: &impl Port,
        id: i64,
        pq: bool,
        log: Logger,
    ) -> Option<Inbound> {
        if pq || !self.open.contains(&id) {
            return None;
        }
        self.refuse(port, id, log);
        Some(Inbound::Closed(transport_ref(id)))
    }

    pub(super) fn admits(&self, id: i64) -> bool {
        self.open.contains(&id)
    }

    /// Whether the engine should hear that `id` closed.
    pub(super) fn closed(&mut self, id: i64) -> bool {
        let refused = self.refused.remove(&id);
        self.open.remove(&id) && !refused
    }
}

/// Re-announces the friends the client already had as `Opened`, before any of their frames:
/// the engine treats a known ref as a re-open (a fresh session, no unbound deadline) and an
/// unknown one as new. Connecting friends are left to their own `FriendAdd`.
pub(super) fn reannounce(
    port: &impl Port,
    gate: &mut Gate,
    inbound: &Sender<Inbound>,
    log: Logger,
) -> bool {
    let friends = port.ready_friends();
    if !friends.is_empty() {
        log.info(format_args!(
            "re-announcing {} connection(s)",
            friends.len()
        ));
    }
    friends.into_iter().all(|(id, pq)| {
        gate.opened(port, id, pq, log)
            .is_none_or(|input| inbound.send(input).is_ok())
    })
}
