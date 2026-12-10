//! The reader thread: client events in, engine input out.

use crossbeam_channel::Sender;
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::command::attachment::parse_caption;
use zaun_community_protocol::command::object::UploadFailure;

use super::files::{arrived, prepare};
use super::gate::{Gate, admit, reannounce};
use super::refs::transport_ref;
use crate::prelude::*;
use crate::runtime::silence::Silence;
use crate::transport::{Port, TransportEvent, UploadEnd};

/// What the reader admits by, and where it notes member traffic.
pub struct Limits<'a> {
    /// `[host] max_connections`.
    pub max_connections: usize,
    /// Every admitted frame is noted here, for the silence watchdog.
    pub silence: &'a Silence,
    /// Where the handles of sends the relay took, or the client gave up on, go: the sender
    /// thread holds a connection's frames until its message on the way is taken. `None`
    /// ignores them.
    pub sends_done: Option<&'a Sender<u64>>,
}

/// Re-announces existing friends, then reads `events` until they end, the client exits, or
/// the engine hangs up.
pub fn read(
    events: impl Iterator<Item = TransportEvent>,
    port: &impl Port,
    files: &Files,
    inbound: &Sender<Inbound>,
    limits: &Limits<'_>,
    log: Logger,
) {
    let max_connections = limits.max_connections;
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
                log.debug(format_args!("connection {id} opened"));
                gate.opened(port, id, pq, log)
            }
            TransportEvent::Changed(id, pq) => gate.changed(id, pq, log),
            TransportEvent::Frame(id, frame) if gate.frame(id) => {
                limits.silence.heard();
                log.debug(format_args!("connection {id}: {} bytes in", frame.len()));
                Some(Inbound::Text(transport_ref(id), frame))
            }
            TransportEvent::Frame(id, _) => {
                log.debug(format_args!(
                    "connection {id}: frame dropped (not admitted, or no post-quantum)"
                ));
                None
            }
            TransportEvent::Closed(id) => {
                log.debug(format_args!("connection {id} closed"));
                gate.closed(id).then(|| Inbound::Closed(transport_ref(id)))
            }
            TransportEvent::FileOffered {
                friend,
                item,
                caption,
                size,
            } if gate.admits(friend) => Some(Inbound::FileOffered {
                from: transport_ref(friend),
                offer: item.to_string(),
                caption,
                size,
            }),
            TransportEvent::FileOffered { .. } => None,
            TransportEvent::FileArrived { friend, item, path } => {
                arrived(files, friend, item, &path, log)
            }
            TransportEvent::FileFailed { friend, item } => {
                files.arrived(friend, item).map(|file| Inbound::FileFailed {
                    file,
                    reason: UploadFailure::Transfer,
                })
            }
            TransportEvent::FileSendEnded { friend, caption } => parse_caption(&caption)
                .and_then(|id| files.sent(friend, id))
                .map(|file| {
                    log.debug(format_args!("connection {friend}: attachment send ended"));
                    Inbound::FileSent {
                        to: transport_ref(friend),
                        file,
                    }
                }),
            TransportEvent::Offline(offline) => {
                let state = if offline { "unreachable" } else { "reachable" };
                log.warn(format_args!("relays {state}"));
                None
            }
            // The operator's view of a connection out of step: which one, and that it mends.
            TransportEvent::RatchetSync(id, state) => {
                log.warn(format_args!("connection {id}: ratchet re-sync {state}"));
                None
            }
            TransportEvent::Undecryptable(id) => {
                log.warn(format_args!(
                    "connection {id}: a message did not decrypt (re-synced on the next)"
                ));
                None
            }
            TransportEvent::Sent(handle) => {
                if let Some(done) = limits.sends_done {
                    // A full queue only delays the frames held for it (`lanes.rs`).
                    let _ = done.try_send(handle);
                }
                None
            }
            TransportEvent::NotDelivered(handle) => {
                log.warn(format_args!(
                    "SimpleX request failed: send {handle}: not delivered"
                ));
                if let Some(done) = limits.sends_done {
                    let _ = done.try_send(handle);
                }
                None
            }
            TransportEvent::Failed(what) => {
                log.warn(format_args!("SimpleX request failed: {what}"));
                None
            }
            // A download the client refused before offering it (the upload failed or
            // expired, too many transfers): its slot is free now, not after the engine's
            // deadline, so the member can ask again.
            TransportEvent::Refused { handle, code } => {
                log.warn(format_args!("SimpleX send {handle} refused with {code}"));
                if let Some(done) = limits.sends_done {
                    let _ = done.try_send(handle);
                }
                files
                    .refused(handle)
                    .map(|(friend, file)| Inbound::FileSent {
                        to: transport_ref(friend),
                        file,
                    })
            }
            TransportEvent::UploadEnded { name, end } => {
                let end_failed = matches!(end, UploadEnd::Failed(_));
                match end {
                    UploadEnd::Failed(why) => {
                        log.warn(format_args!("an attachment upload failed: {why}"));
                    }
                    UploadEnd::Up => log.debug(format_args!("an attachment upload is up")),
                    UploadEnd::Deleted => {}
                }
                prepare(port, files, log, |p, now| p.ended(&name, now));
                // A relay upload that failed is gone from the servers (or expired): its
                // attachment ends now.
                match (crate::files::relay::relay_of(&name), end_failed) {
                    (Some(file), true) => Some(Inbound::RelayGone(file)),
                    _ => None,
                }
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
