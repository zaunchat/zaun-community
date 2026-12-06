//! The transport side: a reader thread turning client events into engine input and answering
//! address requests, and a sender thread performing the engine's effects in order.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use zaun_community_engine::transport::{
    Control, Effects, FileRef, Inbound, Outbound, TransportRef,
};
use zaun_community_protocol::command::attachment::parse_caption;
use zaun_community_protocol::command::object::UploadFailure;

use super::local::LocalRoute;
use crate::files::{Files, Prepares, upload_name};
use crate::log::Logger;
use crate::transport::{Port, ReceiveError, TransportEvent, UploadEnd};

fn transport_ref(friend: i64) -> TransportRef {
    TransportRef(friend.to_string())
}

fn friend_id(to: &TransportRef) -> Option<i64> {
    to.0.parse().ok()
}

/// A round's texts grouped by connection: each connection's frames in order, connections in
/// the order of their first text (they are independent of each other). One map lookup per
/// text, so a round to 1 000 online members is not quadratic.
fn by_friend(sends: impl IntoIterator<Item = Outbound>, log: Logger) -> Vec<(i64, Vec<String>)> {
    let mut groups: Vec<(i64, Vec<String>)> = Vec::new();
    let mut index: HashMap<i64, usize> = HashMap::new();
    for out in sends {
        let Some(friend) = friend_id(&out.to) else {
            log.warn(format_args!("dropping a text to a non-SimpleX connection"));
            continue;
        };
        match index.get(&friend) {
            Some(&i) => {
                if let Some((_, texts)) = groups.get_mut(i) {
                    texts.push(out.text);
                }
            }
            None => {
                index.insert(friend, groups.len());
                groups.push((friend, vec![out.text]));
            }
        }
    }
    groups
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
/// A received file: moved into the attachment folder and measured, for the engine.
fn arrived(
    files: &Files,
    friend: i64,
    item: i64,
    path: &std::path::Path,
    log: Logger,
) -> Option<Inbound> {
    let Some(file) = files.arrived(friend, item) else {
        log.debug(format_args!(
            "connection {friend}: a file the host did not ask for"
        ));
        return None;
    };
    Some(match files.take_in(path, file) {
        Ok((size, sha3_256)) => {
            log.debug(format_args!(
                "connection {friend}: attachment received, {size} bytes"
            ));
            Inbound::FileReceived {
                file,
                size,
                sha3_256,
            }
        }
        Err(e) => {
            log.warn(format_args!(
                "connection {friend}: attachment not stored: {}",
                e.kind()
            ));
            Inbound::FileFailed {
                file,
                reason: UploadFailure::Transfer,
            }
        }
    })
}

/// What the reader admits by, and where it notes member traffic.
pub struct Limits<'a> {
    /// `[host] max_connections`.
    pub max_connections: usize,
    /// Every admitted frame is noted here, for the silence watchdog.
    pub silence: &'a super::silence::Silence,
}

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
            TransportEvent::Changed(id, pq) => gate.changed(port, id, pq, log),
            TransportEvent::Frame(id, frame) if gate.admits(id) => {
                limits.silence.heard();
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
            TransportEvent::Failed(what) => {
                log.warn(format_args!("SimpleX request failed: {what}"));
                None
            }
            // A download the client refused before offering it (the upload failed or
            // expired, too many transfers): its slot is free now, not after the engine's
            // deadline, so the member can ask again.
            TransportEvent::Refused { handle, code } => {
                log.warn(format_args!("SimpleX send {handle} refused with {code}"));
                files
                    .refused(handle)
                    .map(|(friend, file)| Inbound::FileSent {
                        to: transport_ref(friend),
                        file,
                    })
            }
            TransportEvent::UploadEnded { name, end } => {
                match end {
                    UploadEnd::Failed(why) => {
                        log.warn(format_args!("an attachment upload failed: {why}"));
                    }
                    UploadEnd::Up => log.debug(format_args!("an attachment upload is up")),
                    UploadEnd::Deleted => {}
                }
                prepare(port, files, log, |p, now| p.ended(&name, now));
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
/// Tells the engine about a transfer that failed to start; never blocks (the engine may be
/// waiting for this thread), so a full queue drops the report and the engine's own deadline
/// frees the slot instead.
fn report(inbound: &Sender<Inbound>, input: Inbound, log: Logger) {
    if inbound.try_send(input).is_err() {
        log.warn(format_args!(
            "engine queue full: a transfer report was dropped"
        ));
    }
}

fn file_control(
    control: Control,
    port: &impl Port,
    files: &Files,
    inbound: &Sender<Inbound>,
    log: Logger,
) {
    match control {
        Control::ReceiveFile { from, offer, file } => {
            let (Some(friend), Ok(item)) = (friend_id(&from), offer.parse::<i64>()) else {
                return;
            };
            files.expect(friend, item, file);
            if let Err(e) = port.receive_file(friend, item) {
                log.warn(format_args!("connection {friend}: receive failed: {e}"));
                files.arrived(friend, item);
                let reason = match e {
                    ReceiveError::UnknownServer => UploadFailure::FileServer,
                    ReceiveError::Failed(_) => UploadFailure::Transfer,
                };
                report(inbound, Inbound::FileFailed { file, reason }, log);
            }
        }
        Control::SendFile { to, file, caption } => {
            let Some(friend) = friend_id(&to) else {
                return;
            };
            log.debug(format_args!("connection {friend}: sending an attachment"));
            files.sending(friend, file);
            let upload = upload_name(file);
            match port.send_file(friend, &upload, &files.path(file), &caption) {
                Ok(handle) => {
                    if files.sent_as(friend, file, handle) {
                        report(inbound, Inbound::FileSent { to, file }, log);
                    }
                }
                Err(e) => {
                    log.warn(format_args!("connection {friend}: file send failed: {e}"));
                    files.sent(friend, file.attachment);
                    report(inbound, Inbound::FileSent { to, file }, log);
                }
            }
        }
        Control::RemoveFile(file) => {
            // Out of the prepares before the upload is deleted, under their lock: the reader
            // thread cannot start it after its `DeleteUpload`.
            prepare(port, files, log, |p, now| {
                let start = p.forget(file, now);
                port.drop_upload(&upload_name(file));
                start
            });
            remove(files, file, log);
        }
        Control::PrepareFile(file) => prepare(port, files, log, |p, now| p.add(file, now)),
        // Routed to the local bot runtime before this point.
        Control::Close(_) | Control::Bot(_) => {}
    }
}

/// Runs `step` on the prepares ([`crate::files::Prepares`]) and starts the uploads it frees,
/// ahead of their first download, all under the prepares' lock. A refused one is only logged
/// (the first download makes it) and lets the next one start.
fn prepare(
    port: &impl Port,
    files: &Files,
    log: Logger,
    step: impl FnOnce(&mut Prepares, u64) -> Vec<FileRef>,
) {
    files.with_prepares(|p, now| {
        let mut start = std::collections::VecDeque::from(step(p, now));
        while let Some(file) = start.pop_front() {
            let upload = upload_name(file);
            if let Err(e) = port.prepare_upload(&upload, &files.path(file)) {
                log.warn(format_args!("an attachment upload not started: {e}"));
                start.extend(p.ended(&upload, now));
            }
        }
    });
}

fn remove(files: &Files, file: FileRef, log: Logger) {
    if let Err(e) = files.remove(file) {
        log.warn(format_args!("attachment not removed: {}", e.kind()));
    }
}

/// How long the sender waits for more effects after one, so that the frames the engine makes
/// for one connection in a burst (the answers to commands that arrived together) share SimpleX
/// messages (specification §5.4: never more than 100 ms in all).
const GATHER: Duration = Duration::from_millis(3);
/// The most effects one round waits for: 16 × 3 ms stays under the 100 ms of §5.4.
const GATHER_ROUNDS: usize = 16;

/// Where the sender thread performs effects: SimpleX for numeric refs, the local route for
/// `bot:` refs.
pub(crate) struct Out<'a, P> {
    /// The SimpleX client.
    pub(crate) port: &'a P,
    /// The attachment folder.
    pub(crate) files: &'a Files,
    /// Hosted bots' connections (ADR-0019).
    pub(crate) route: &'a LocalRoute,
}

impl<P> Out<'_, P> {
    /// Hands `batch`'s local items to the route at once, so a bot never waits for the
    /// SimpleX gather; whether anything is left for SimpleX.
    fn local_first(&self, batch: &mut Effects, log: Logger) -> bool {
        let dropped = self.route.take_local(batch);
        if dropped > 0 {
            log.debug(format_args!(
                "{dropped} local item(s) dropped: no bot runtime"
            ));
        }
        !batch.is_empty()
    }
}

pub fn send<P: Port>(
    effects: &Receiver<Effects>,
    out: &Out<'_, P>,
    inbound: &Sender<Inbound>,
    log: Logger,
) {
    let (port, files) = (out.port, out.files);
    while let Ok(mut first) = effects.recv() {
        if !out.local_first(&mut first, log) {
            continue;
        }
        let mut round = vec![first];
        // Bounded by count, not a clock: at most GATHER_ROUNDS waits of GATHER each.
        for _ in 0..GATHER_ROUNDS {
            match effects.recv_timeout(GATHER) {
                Ok(mut more) => {
                    if out.local_first(&mut more, log) {
                        round.push(more);
                    }
                }
                Err(_) => break,
            }
        }
        let sends = round.iter_mut().flat_map(|b| std::mem::take(&mut b.send));
        for (friend, texts) in by_friend(sends, log) {
            let bytes: usize = texts.iter().map(String::len).sum();
            match port.send_many(friend, &texts) {
                Ok(handle) => log.debug(format_args!(
                    "connection {friend}: {} frames, {bytes} bytes out as send {handle}",
                    texts.len()
                )),
                Err(e) => log.warn(format_args!("connection {friend}: send failed: {e}")),
            }
        }
        for control in round.into_iter().flat_map(|b| b.control) {
            match control {
                Control::Close(to) => match friend_id(&to) {
                    Some(friend) => {
                        log.debug(format_args!("closing connection {friend}"));
                        if let Err(e) = port.remove(friend) {
                            log.warn(format_args!("connection {friend}: close failed: {e}"));
                        }
                    }
                    None => log.warn(format_args!("cannot close a non-SimpleX connection")),
                },
                other => file_control(other, port, files, inbound, log),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crossbeam_channel::unbounded;
    use zaun_community_protocol::ids::{AttachmentId, CommunityId};

    use super::*;
    use crate::log::Level;
    use crate::runtime::fakes::{Call, FakePort};
    use crate::transport::TransportError;

    fn refused(refusal: ReceiveError) -> (Vec<Call>, Vec<Inbound>) {
        let (calls_tx, calls) = unbounded();
        let (inbound_tx, inbound) = unbounded();
        let port = FakePort {
            calls: calls_tx,
            connections: 0,
            friends: Vec::new(),
            refuse_files: Some(refusal),
        };
        let files = Files::new(std::path::Path::new("/nonexistent"));
        let file = FileRef {
            community: CommunityId::from_bytes([1; 32]),
            attachment: AttachmentId::from_bytes([2; 16]),
        };
        let control = Control::ReceiveFile {
            from: transport_ref(4),
            offer: "9".to_owned(),
            file,
        };
        file_control(control, &port, &files, &inbound_tx, Logger::new(Level::Off));
        (calls.try_iter().collect(), inbound.try_iter().collect())
    }

    #[test]
    fn a_round_is_grouped_per_connection_in_order() {
        let text = |to: &str, text: &str| Outbound {
            to: TransportRef(to.to_owned()),
            text: text.to_owned(),
        };
        let sends = [
            text("7", "a"),
            text("3", "b"),
            text("bot:x", "dropped"),
            text("7", "c"),
            text("5", "d"),
            text("3", "e"),
            text("7", "f"),
        ];
        let groups = by_friend(sends, Logger::new(Level::Off));
        let want: Vec<(i64, Vec<String>)> = vec![
            (7, vec!["a".into(), "c".into(), "f".into()]),
            (3, vec!["b".into(), "e".into()]),
            (5, vec!["d".into()]),
        ];
        assert_eq!(groups, want);
    }

    #[test]
    fn a_refused_receive_reports_the_upload_failed_with_its_reason() {
        let file = FileRef {
            community: CommunityId::from_bytes([1; 32]),
            attachment: AttachmentId::from_bytes([2; 16]),
        };
        let (calls, reports) = refused(ReceiveError::UnknownServer);
        assert_eq!(calls, [Call::Receive(4, 9)]);
        assert_eq!(
            reports,
            [Inbound::FileFailed {
                file,
                reason: UploadFailure::FileServer,
            }]
        );
        let (_, reports) = refused(ReceiveError::Failed(TransportError("busy".to_owned())));
        assert_eq!(
            reports,
            [Inbound::FileFailed {
                file,
                reason: UploadFailure::Transfer,
            }]
        );
    }

    #[test]
    fn every_download_of_an_attachment_names_one_upload_and_removing_it_drops_the_upload() {
        let (calls_tx, calls) = unbounded();
        let (inbound_tx, _inbound) = unbounded();
        let port = FakePort {
            calls: calls_tx,
            connections: 0,
            friends: Vec::new(),
            refuse_files: None,
        };
        let dir = std::path::Path::new("/simplex");
        let files = Files::new(dir);
        let file = FileRef {
            community: CommunityId::from_bytes([1; 32]),
            attachment: AttachmentId::from_bytes([2; 16]),
        };
        let log = Logger::new(Level::Off);
        for to in [4, 5] {
            let caption = "zaun-attachment:x".to_owned();
            let to = transport_ref(to);
            let control = Control::SendFile { to, file, caption };
            file_control(control, &port, &files, &inbound_tx, log);
        }
        file_control(Control::RemoveFile(file), &port, &files, &inbound_tx, log);
        let name = format!("zaun/{}", file.relative_path());
        let path = files.path(file);
        let caption = "zaun-attachment:x".to_owned();
        assert_eq!(
            calls.try_iter().collect::<Vec<_>>(),
            [
                Call::SendFile(4, name.clone(), path.clone(), caption.clone()),
                Call::SendFile(5, name.clone(), path, caption),
                Call::DropUpload(name),
            ]
        );
    }

    #[test]
    fn a_download_the_client_refuses_frees_its_slot_at_once() {
        let (calls_tx, _calls) = unbounded();
        let (inbound_tx, inbound) = unbounded();
        let port = FakePort {
            calls: calls_tx,
            connections: 0,
            friends: Vec::new(),
            refuse_files: None,
        };
        let files = Files::new(std::path::Path::new("/simplex"));
        let file = FileRef {
            community: CommunityId::from_bytes([1; 32]),
            attachment: AttachmentId::from_bytes([2; 16]),
        };
        let log = Logger::new(Level::Off);
        let caption = "zaun-attachment:x".to_owned();
        let control = Control::SendFile {
            to: transport_ref(4),
            file,
            caption,
        };
        // The fake's handle for a send to friend 4 is 4.
        file_control(control, &port, &files, &inbound_tx, log);
        let events = [
            TransportEvent::Refused {
                handle: 9,
                code: "SX-CHT-006".to_owned(),
            },
            TransportEvent::Refused {
                handle: 4,
                code: "SX-CHT-006".to_owned(),
            },
        ];
        let silence = super::super::silence::Silence::new(std::sync::Arc::new(
            zaun_community_engine::clock::ManualClock::new(0),
        ));
        let limits = Limits {
            max_connections: 10,
            silence: &silence,
        };
        read(events.into_iter(), &port, &files, &inbound_tx, &limits, log);
        assert_eq!(
            inbound.try_iter().collect::<Vec<_>>(),
            [Inbound::FileSent {
                to: transport_ref(4),
                file,
            }]
        );
        assert_eq!(files.sent(4, file.attachment), None);
    }

    #[test]
    fn posted_files_are_put_up_one_at_a_time_and_a_removed_one_is_dropped_not_prepared() {
        let (calls_tx, calls) = unbounded();
        let (inbound_tx, _inbound) = unbounded();
        let port = FakePort {
            calls: calls_tx,
            connections: 0,
            friends: Vec::new(),
            refuse_files: None,
        };
        let files = Files::new(std::path::Path::new("/simplex"));
        let log = Logger::new(Level::Off);
        let file = |n: u8| FileRef {
            community: CommunityId::from_bytes([1; 32]),
            attachment: AttachmentId::from_bytes([n; 16]),
        };
        let prepared = |n: u8| Call::PrepareUpload(upload_name(file(n)), files.path(file(n)));
        for n in 1..=4 {
            file_control(
                Control::PrepareFile(file(n)),
                &port,
                &files,
                &inbound_tx,
                log,
            );
        }
        assert_eq!(calls.try_iter().collect::<Vec<_>>(), [prepared(1)]);
        // 3 is deleted while it waits: its upload is dropped and never made.
        file_control(
            Control::RemoveFile(file(3)),
            &port,
            &files,
            &inbound_tx,
            log,
        );
        assert_eq!(
            calls.try_iter().collect::<Vec<_>>(),
            [Call::DropUpload(upload_name(file(3)))]
        );
        // 1 is up: 2 starts, then 4. A download of 1 sends from the same upload.
        prepare(&port, &files, log, |p, now| {
            p.ended(&upload_name(file(1)), now)
        });
        assert_eq!(calls.try_iter().collect::<Vec<_>>(), [prepared(2)]);
        prepare(&port, &files, log, |p, now| {
            p.ended(&upload_name(file(2)), now)
        });
        assert_eq!(calls.try_iter().collect::<Vec<_>>(), [prepared(4)]);
        let caption = "zaun-attachment:x".to_owned();
        let to = transport_ref(7);
        let control = Control::SendFile {
            to,
            file: file(1),
            caption: caption.clone(),
        };
        file_control(control, &port, &files, &inbound_tx, log);
        assert_eq!(
            calls.try_iter().collect::<Vec<_>>(),
            [Call::SendFile(
                7,
                upload_name(file(1)),
                files.path(file(1)),
                caption
            )]
        );
    }
}
