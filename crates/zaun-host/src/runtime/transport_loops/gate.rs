//! Which connections reach the engine: the connection cap on address requests, and the
//! post-quantum gate on every connection.

use std::collections::{HashMap, HashSet};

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
/// re-announces it in the middle of one) gets a grace of [`PQ_GRACE_FRAMES`] frames: the
/// re-synced ratchet's root comes from a hybrid X3DH with the KEM, and the KEM is on again in
/// both directions once each side has received a message from the new ratchet. Past the grace
/// it is closed as before.
#[derive(Default)]
pub(super) struct Gate {
    /// Connections the engine knows of (post-quantum, or within their grace).
    open: HashSet<i64>,
    /// Connections closed for want of post-quantum; their removal is not passed on.
    refused: HashSet<i64>,
    /// Open connections that lost post-quantum, and the frames each may still pass. Eviction:
    /// when post-quantum is back, the grace runs out, or the connection closes.
    degraded: HashMap<i64, u32>,
}

/// Frames a connection that lost post-quantum may still pass while its ratchet settles.
pub(crate) const PQ_GRACE_FRAMES: u32 = 32;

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
    /// post-quantum it is in the middle of a ratchet re-sync, so it gets the grace.
    pub(super) fn reopened(&mut self, id: i64, pq: bool, log: Logger) -> Option<Inbound> {
        if !pq {
            self.degrade(id, log);
        }
        self.refused.remove(&id);
        self.open.insert(id);
        Some(Inbound::Opened(transport_ref(id)))
    }

    /// An open connection's post-quantum state changed: off starts its grace, on ends it.
    pub(super) fn changed(&mut self, id: i64, pq: bool, log: Logger) -> Option<Inbound> {
        if pq {
            if self.degraded.remove(&id).is_some() {
                log.info(format_args!(
                    "connection {id}: post-quantum both ways again"
                ));
            }
        } else if self.open.contains(&id) {
            self.degrade(id, log);
        }
        None
    }

    fn degrade(&mut self, id: i64, log: Logger) {
        if let std::collections::hash_map::Entry::Vacant(e) = self.degraded.entry(id) {
            log.warn(format_args!(
                "connection {id}: no post-quantum ratchet in both directions (a re-sync?); \
                 {PQ_GRACE_FRAMES} frames of grace"
            ));
            e.insert(PQ_GRACE_FRAMES);
        }
    }

    /// Whether a frame from `id` reaches the engine: an open connection's, while a degraded
    /// one has grace left. One that runs out is closed, and the engine hears `Closed`.
    pub(super) fn frame(
        &mut self,
        port: &impl Port,
        id: i64,
        log: Logger,
    ) -> Result<(), Option<Inbound>> {
        if !self.open.contains(&id) {
            return Err(None);
        }
        let Some(left) = self.degraded.get_mut(&id) else {
            return Ok(());
        };
        if *left > 0 {
            *left -= 1;
            return Ok(());
        }
        self.degraded.remove(&id);
        self.refuse(port, id, log);
        Err(Some(Inbound::Closed(transport_ref(id))))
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
            .is_none_or(|input| inbound.send(input).is_ok())
    })
}
