//! Which connections reach the engine: the connection cap on address requests, and the
//! post-quantum gate on every connection.

use std::collections::HashSet;

use crossbeam_channel::Sender;
use zaun_community_engine::transport::Inbound;

use super::refs::transport_ref;
use crate::prelude::*;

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
///
/// A connection that was post-quantum and reports it off (a ratchet re-sync, or a restart that
/// re-announces it in the middle of one) is kept, but carries nothing until the KEM is on in
/// both directions again: its frames are dropped here, and the engine (told
/// [`Inbound::PostQuantum`]) sends nothing on it and closes it if post-quantum is not back in
/// time. The agents' own content-free `EREADY` exchange completes the re-sync and turns the KEM
/// on both ways.
#[derive(Default)]
pub(super) struct Gate {
    /// Connections the engine knows of.
    open: HashSet<i64>,
    /// Connections closed for want of post-quantum; their removal is not passed on.
    refused: HashSet<i64>,
    /// Open connections waiting for post-quantum. Eviction: when it is back, or the connection
    /// closes.
    degraded: HashSet<i64>,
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

    /// `Opened` for a connection re-announced after a restart: one the engine knew. Without
    /// post-quantum it is in the middle of a ratchet re-sync: the engine hears that first, so
    /// it sends nothing on it, not even the restart's nudge.
    pub(super) fn reopened(&mut self, id: i64, pq: bool, log: Logger) -> Vec<Inbound> {
        let mut out = Vec::new();
        if !pq && self.degraded.insert(id) {
            log.warn(format_args!(
                "connection {id}: no post-quantum ratchet in both directions (a re-sync?); \
                 nothing goes on it until it is back"
            ));
            out.push(Inbound::PostQuantum(transport_ref(id), false));
        }
        self.refused.remove(&id);
        self.open.insert(id);
        out.push(Inbound::Opened(transport_ref(id)));
        out
    }

    /// An open connection's post-quantum state changed: the engine holds or resumes it.
    pub(super) fn changed(&mut self, id: i64, pq: bool, log: Logger) -> Option<Inbound> {
        if !self.open.contains(&id) {
            return None;
        }
        let changed = if pq {
            self.degraded.remove(&id)
        } else {
            self.degraded.insert(id)
        };
        if !changed {
            return None;
        }
        if pq {
            log.info(format_args!(
                "connection {id}: post-quantum both ways again"
            ));
        } else {
            log.warn(format_args!(
                "connection {id}: no post-quantum ratchet in both directions (a re-sync?); \
                 nothing goes on it until it is back"
            ));
        }
        Some(Inbound::PostQuantum(transport_ref(id), pq))
    }

    /// Whether a frame from `id` reaches the engine: an open connection's with post-quantum
    /// both ways. One sent without it is dropped (the client sends it again).
    pub(super) fn frame(&self, id: i64) -> bool {
        self.open.contains(&id) && !self.degraded.contains(&id)
    }

    pub(super) fn admits(&self, id: i64) -> bool {
        self.open.contains(&id)
    }

    /// Whether the engine should hear that `id` closed.
    pub(super) fn closed(&mut self, id: i64) -> bool {
        self.degraded.remove(&id);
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
        gate.reopened(id, pq, log)
            .into_iter()
            .all(|input| inbound.send(input).is_ok())
    })
}
