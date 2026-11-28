//! The transport side: a reader thread turning client events into engine input and answering
//! address requests, and a sender thread performing the engine's effects in order.

use std::collections::HashSet;

use crossbeam_channel::{Receiver, Sender};
use zaun_community_engine::transport::{Control, Effects, Inbound, TransportRef};

use crate::log::Logger;
use crate::transport::{Port, TransportEvent};

fn transport_ref(friend: i64) -> TransportRef {
    TransportRef(friend.to_string())
}

fn friend_id(to: &TransportRef) -> Option<i64> {
    to.0.parse().ok()
}

/// Accepts `request` while the host holds fewer than `max` connections, else rejects it so it
/// does not occupy one of the client's 50 pending slots. The cap is soft: requests accepted
/// before the chat list shows them may overshoot it by the size of a burst.
fn admit(port: &impl Port, request: i64, max: usize, log: Logger) {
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
struct Gate {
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
    fn opened(&mut self, port: &impl Port, id: i64, pq: bool, log: Logger) -> Option<Inbound> {
        if !pq {
            self.refuse(port, id, log);
            return None;
        }
        self.refused.remove(&id);
        self.open.insert(id);
        Some(Inbound::Opened(transport_ref(id)))
    }

    /// `Closed` when an open connection lost post-quantum (it is closed too).
    fn changed(&mut self, port: &impl Port, id: i64, pq: bool, log: Logger) -> Option<Inbound> {
        if pq || !self.open.contains(&id) {
            return None;
        }
        self.refuse(port, id, log);
        Some(Inbound::Closed(transport_ref(id)))
    }

    fn admits(&self, id: i64) -> bool {
        self.open.contains(&id)
    }

    /// Whether the engine should hear that `id` closed.
    fn closed(&mut self, id: i64) -> bool {
        let refused = self.refused.remove(&id);
        self.open.remove(&id) && !refused
    }
}

/// Re-announces the friends the client already had as `Opened`, before any of their frames:
/// the engine treats a known ref as a re-open (a fresh session, no unbound deadline) and an
/// unknown one as new. Connecting friends are left to their own `FriendAdd`.
fn reannounce(port: &impl Port, gate: &mut Gate, inbound: &Sender<Inbound>, log: Logger) -> bool {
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

/// Re-announces existing friends, then reads `events` until they end, the client exits, or
/// the engine hangs up.
pub fn read(
    events: impl Iterator<Item = TransportEvent>,
    port: &impl Port,
    inbound: &Sender<Inbound>,
    max_connections: usize,
    log: Logger,
) {
    let mut gate = Gate::default();
    if !reannounce(port, &mut gate, inbound, log) {
        return;
    }
    for event in events {
        let input = match event {
            TransportEvent::Request(id) => {
                admit(port, id, max_connections, log);
                None
            }
            TransportEvent::Opened(id, pq) => {
                log.info(format_args!("connection {id} opened"));
                gate.opened(port, id, pq, log)
            }
            TransportEvent::Changed(id, pq) => gate.changed(port, id, pq, log),
            TransportEvent::Frame(id, frame) if gate.admits(id) => {
                log.debug(format_args!("connection {id}: {} bytes in", frame.len()));
                Some(Inbound::Text(transport_ref(id), frame))
            }
            TransportEvent::Frame(id, _) => {
                log.debug(format_args!(
                    "connection {id}: frame dropped (not admitted)"
                ));
                None
            }
            TransportEvent::Closed(id) => {
                log.info(format_args!("connection {id} closed"));
                gate.closed(id).then(|| Inbound::Closed(transport_ref(id)))
            }
            TransportEvent::Offline(offline) => {
                let state = if offline { "unreachable" } else { "reachable" };
                log.warn(format_args!("relays {state}"));
                None
            }
            TransportEvent::Failed(what) => {
                log.warn(format_args!("SimpleX request failed: {what}"));
                None
            }
            TransportEvent::Exited => {
                log.error(format_args!("the SimpleX client engine stopped"));
                return;
            }
            TransportEvent::Ignored => None,
        };
        if let Some(input) = input
            && inbound.send(input).is_err()
        {
            return;
        }
    }
}

/// Performs effects until the engine thread hangs up: texts first, then controls, in order.
pub fn send(effects: &Receiver<Effects>, port: &impl Port, log: Logger) {
    for batch in effects {
        for out in batch.send {
            let Some(friend) = friend_id(&out.to) else {
                log.warn(format_args!("dropping a text to a non-SimpleX connection"));
                continue;
            };
            match port.send(friend, &out.text) {
                Ok(handle) => log.debug(format_args!(
                    "connection {friend}: {} bytes out as send {handle}",
                    out.text.len()
                )),
                Err(e) => log.warn(format_args!("connection {friend}: send failed: {e}")),
            }
        }
        for control in batch.control {
            match control {
                Control::Close(to) => match friend_id(&to) {
                    Some(friend) => {
                        log.info(format_args!("closing connection {friend}"));
                        if let Err(e) = port.remove(friend) {
                            log.warn(format_args!("connection {friend}: close failed: {e}"));
                        }
                    }
                    None => log.warn(format_args!("cannot close a non-SimpleX connection")),
                },
            }
        }
    }
}
