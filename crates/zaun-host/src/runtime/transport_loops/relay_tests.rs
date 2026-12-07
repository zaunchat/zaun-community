//! Relay-only attachments on the transport: sent, deleted and forgotten through the member's
//! adopted upload, never from bytes at the host; a kept one fetched into the folder.

use crossbeam_channel::unbounded;
use zaun_community_engine::transport::{Control, FileRef, Inbound, RelayFile};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, CommunityId};
use zeroize::Zeroizing;

use super::files::file_control;
use super::refs::transport_ref;
use crate::files::Files;
use crate::files::relay::relay_name;
use crate::log::{Level, Logger};
use crate::runtime::fakes::{Call, FakePort};

fn setup() -> (
    FakePort,
    crossbeam_channel::Receiver<Call>,
    tempfile::TempDir,
) {
    let (calls_tx, calls) = unbounded();
    let port = FakePort {
        calls: calls_tx,
        connections: 0,
        friends: Vec::new(),
        refuse_files: None,
    };
    (port, calls, tempfile::tempdir().unwrap())
}

fn file() -> FileRef {
    FileRef {
        community: CommunityId::from_bytes([1; 32]),
        attachment: AttachmentId::from_bytes([2; 16]),
    }
}

fn relay() -> RelayFile {
    RelayFile {
        sender: Zeroizing::new("party: sender".into()),
        size: 5,
        expires_at: 9_000,
    }
}

/// Every file under `dir`, recursively.
fn on_disk(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| {
                if e.path().is_dir() {
                    on_disk(&e.path())
                } else {
                    1
                }
            })
            .sum()
    })
}

#[test]
fn a_relay_file_is_sent_deleted_and_forgotten_through_the_adopted_upload_never_from_disk() {
    let (port, calls, dir) = setup();
    let files = Files::new(dir.path());
    let (inbound_tx, _inbound) = unbounded();
    let log = Logger::new(Level::Off);
    let caption = "zaun-attachment:x".to_owned();
    let send = Control::SendFile {
        to: transport_ref(4),
        file: file(),
        caption: caption.clone(),
        relay: Some(relay()),
    };
    file_control(send, &port, &files, &inbound_tx, log);
    let gone = Control::DeleteRelay {
        file: file(),
        relay: relay(),
    };
    file_control(gone, &port, &files, &inbound_tx, log);
    file_control(
        Control::ForgetRelay(file()),
        &port,
        &files,
        &inbound_tx,
        log,
    );
    let name = relay_name(file());
    let label = file().attachment.to_b64();
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        [
            Call::SendRelay(4, name.clone(), label, caption),
            Call::DeleteRelay(name.clone()),
            Call::ForgetRelay(name),
        ]
    );
    assert_eq!(
        on_disk(dir.path()),
        0,
        "no byte of a relay file is ever written here"
    );
}

#[test]
fn a_relay_file_to_keep_is_fetched_moved_in_and_reported_measured() {
    let (port, calls, dir) = setup();
    let files = Files::new(dir.path());
    let (inbound_tx, inbound) = unbounded();
    let fetch = Control::FetchRelay {
        file: file(),
        relay: relay(),
    };
    file_control(fetch, &port, &files, &inbound_tx, Logger::new(Level::Off));
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        [Call::FetchRelay(files.fetch_dir())]
    );
    assert_eq!(
        inbound.try_iter().collect::<Vec<_>>(),
        [Inbound::FileReceived {
            file: file(),
            size: 5,
            sha3_256: content_hash(b"rrrrr"),
        }]
    );
    assert_eq!(std::fs::read(files.path(file())).unwrap(), b"rrrrr");
    assert_eq!(
        on_disk(&files.fetch_dir()),
        0,
        "nothing left where it was fetched"
    );
}
