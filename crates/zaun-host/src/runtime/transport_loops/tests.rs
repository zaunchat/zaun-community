use crossbeam_channel::unbounded;
use zaun_community_engine::transport::{Control, FileRef, Inbound, Outbound, TransportRef};
use zaun_community_protocol::command::object::UploadFailure;
use zaun_community_protocol::ids::{AttachmentId, CommunityId};

use super::files::{file_control, prepare};
use super::read::{Limits, read};
use super::refs::{by_friend, transport_ref};
use crate::files::{Files, upload_name};
use crate::log::{Level, Logger};
use crate::runtime::fakes::{Call, FakePort};
use crate::transport::{ReceiveError, TransportError, TransportEvent};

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
        let control = Control::SendFile {
            to,
            file,
            caption,
            relay: None,
        };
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
        relay: None,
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
    let silence = crate::runtime::silence::Silence::new(std::sync::Arc::new(
        zaun_community_engine::clock::ManualClock::new(0),
    ));
    let limits = Limits {
        sends_done: None,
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
        relay: None,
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

/// A port that reports when the relay takes a send, recording each `send_many`.
struct LanePort {
    sends: crossbeam_channel::Sender<(i64, Vec<String>)>,
    next: std::sync::atomic::AtomicU64,
}

impl crate::transport::Port for LanePort {
    fn accept(&self, _: i64) -> Result<(), TransportError> {
        Ok(())
    }
    fn reject(&self, _: i64) -> Result<(), TransportError> {
        Ok(())
    }
    fn send(&self, friend: i64, frame: &str) -> Result<u64, TransportError> {
        self.send_many(friend, &[frame.to_owned()])
    }
    fn send_many(&self, friend: i64, frames: &[String]) -> Result<u64, TransportError> {
        self.sends.send((friend, frames.to_vec())).unwrap();
        Ok(self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
    fn reports_sent(&self) -> bool {
        true
    }
    fn remove(&self, _: i64) -> Result<(), TransportError> {
        Ok(())
    }
    fn connections(&self) -> usize {
        0
    }
    fn ready_friends(&self) -> Vec<(i64, bool)> {
        Vec::new()
    }
    fn receive_file(&self, _: i64, _: i64) -> Result<(), ReceiveError> {
        Ok(())
    }
    fn send_file(
        &self,
        _: i64,
        _: &str,
        _: &std::path::Path,
        _: &str,
    ) -> Result<u64, TransportError> {
        Ok(0)
    }
    fn drop_upload(&self, _: &str) {}
    fn prepare_upload(&self, _: &str, _: &std::path::Path) -> Result<(), TransportError> {
        Ok(())
    }
    fn send_relay(
        &self,
        _: i64,
        _: &str,
        _: &str,
        _: &zaun_community_engine::transport::RelayFile,
        _: &str,
    ) -> Result<u64, TransportError> {
        Ok(0)
    }
    fn delete_relay(&self, _: &str, _: &str, _: &zaun_community_engine::transport::RelayFile) {}
    fn forget_relay(&self, _: &str) {}
    fn fetch_relay(
        &self,
        _: &zaun_community_engine::transport::RelayFile,
        _: &std::path::Path,
        _: crate::transport::FetchDone,
    ) {
    }
}

#[test]
fn a_connection_s_frames_wait_for_its_message_on_the_way_and_go_together() {
    use crate::runtime::engine_loop::Burst;
    use std::time::Duration;
    use zaun_community_engine::transport::Effects;

    let to = |friend: i64, text: &str| Outbound {
        to: transport_ref(friend),
        text: text.to_owned(),
    };
    let burst = |texts: Vec<Outbound>| Burst {
        effects: Effects {
            send: texts,
            ..Effects::default()
        },
        more: false,
    };
    let (sends_tx, sends) = unbounded();
    let (effects_tx, effects) = unbounded();
    let (done_tx, done) = unbounded();
    let (inbound_tx, _inbound) = unbounded();
    let handle = std::thread::spawn(move || {
        let port = LanePort {
            sends: sends_tx,
            next: std::sync::atomic::AtomicU64::new(1),
        };
        let files = Files::new(std::path::Path::new("/nonexistent"));
        let route = crate::runtime::local::LocalRoute::default();
        let out = super::Out {
            port: &port,
            files: &files,
            route: &route,
            done: Some(&done),
        };
        super::send(&effects, &out, &inbound_tx, Logger::new(Level::Off));
    });
    let wait = Duration::from_secs(5);
    // Nothing on its way: the frame goes at once, without waiting for more (handle 1).
    effects_tx.send(burst(vec![to(7, "a")])).unwrap();
    assert_eq!(sends.recv_timeout(wait).unwrap(), (7, vec!["a".to_owned()]));
    // While it is on its way, the next frames wait; another connection does not.
    effects_tx
        .send(burst(vec![to(7, "b"), to(9, "x")]))
        .unwrap();
    assert_eq!(sends.recv_timeout(wait).unwrap(), (9, vec!["x".to_owned()]));
    effects_tx.send(burst(vec![to(7, "c")])).unwrap();
    assert!(sends.recv_timeout(Duration::from_millis(100)).is_err());
    // The relay took message 1: both go together, in order.
    done_tx.send(1).unwrap();
    assert_eq!(
        sends.recv_timeout(wait).unwrap(),
        (7, vec!["b".to_owned(), "c".to_owned()])
    );
    drop(effects_tx);
    handle.join().unwrap();
}
