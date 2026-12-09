//! Relay-only attachments through the real `zaun-host` process, over a **local** smp-server and
//! xftp-server only: a member puts the file up with its own SimpleX client, releases it, and
//! hands the host the sender description; the host never holds the bytes, serves a reader a
//! recipient of the member's upload, and takes it off the server when the message is
//! deleted. A second file is kept: the host fetches it with the description it holds.
//!
//! ```sh
//! export ZAUN_LIVE_SMP=$(scripts/local-smp/smp-server.sh start)    # smp://…@127.0.0.1:PORT
//! export ZAUN_LIVE_XFTP=$(scripts/local-smp/xftp-server.sh start)  # xftp://…@127.0.0.1:PORT
//! export ZAUN_LIVE_XFTP_FILES=$LOCAL_SIMPLEX_DIR/xftp-$XFTP_PORT/files
//! cargo test -p zaun-host --test it live_relay:: -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::e2e;

use std::path::Path;
use std::time::Duration;

use serde_json::json;
use simplex_client::types::model::UploadState;
use zaun_community_protocol::b64;
use zaun_community_protocol::client::owner::{self, HostInfo};
use zaun_community_protocol::client::{ClientEvent, Dialled, ExpectedHost, SessionConfig};
use zaun_community_protocol::command::attachment::{Keep, Upload, Uploading};
use zaun_community_protocol::command::message;
use zaun_community_protocol::command::object::Availability;
use zaun_community_protocol::crypto;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, CommunityId};

use e2e::files::{data, download, local_xftp, stored};
use e2e::flow::{answer, create, hello, invite, redeem, send, session};
use e2e::host_proc::HostProc;
use e2e::peer::Peer;
use e2e::{local_smp, run_dir, wait};

/// Puts `bytes` up with `peer`'s own client as `name`, releases it, and returns the sender
/// description and the servers' end (ms).
fn put_up(peer: &mut Peer, name: &str, bytes: &[u8]) -> (String, Option<u64>) {
    let path = peer.dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    let upload = name.to_owned();
    peer.client.upload_file(&upload, &path).unwrap();
    let deadline = e2e::now_ms() + 120_000;
    loop {
        assert!(e2e::now_ms() < deadline, "{name}: no upload result");
        let Ok((got, state)) = peer.uploads.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        if got != upload {
            continue;
        }
        match state {
            UploadState::Ready { .. } => peer.client.release_upload(&upload).unwrap(),
            UploadState::Released { sender, expires } => {
                let end = expires
                    .and_then(|s| u64::try_from(s).ok())
                    .map(|s| s * 1000);
                return (sender.expose().to_owned(), end);
            }
            other => panic!("{name}: {other:?}"),
        }
    }
}

/// `attachment.upload` of a relay-only file; the host's answer.
fn declare(
    peer: &mut Peer,
    c: CommunityId,
    ch: ChannelId,
    bytes: &[u8],
    sender: &str,
    end: Option<u64>,
) -> Uploading {
    let upload: Upload = serde_json::from_value(json!({
        "name": "picture.bin",
        "size": bytes.len(),
        "mime": "application/octet-stream",
        "sha3_256": b64::encode(&crypto::content_hash(bytes)),
        "width": 640, "height": 480,
        "file": {"description": sender, "expires_at": end},
    }))
    .unwrap();
    let sent = send(peer, &upload, Some(c), Some(ch));
    let (_, r) = answer(&mut [peer], 0, &sent, 60);
    r.decode::<Upload>()
        .unwrap_or_else(|e| panic!("attachment.upload: {e:?}"))
}

fn post(peer: &mut Peer, c: CommunityId, ch: ChannelId, ids: &[AttachmentId]) -> message::Sent {
    let body: message::Send =
        serde_json::from_value(json!({"content": "files", "attachments": ids})).unwrap();
    let sent = send(peer, &body, Some(c), Some(ch));
    let (_, r) = answer(&mut [peer], 0, &sent, 60);
    r.decode::<message::Send>().unwrap()
}

/// Every file under the host's attachment folder.
fn host_files(host: &HostProc) -> usize {
    stored(&host.dir.join("simplex").join("zaun-attachments"))
}

fn settled(dir: &Path) -> usize {
    let mut n = stored(dir);
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let now = stored(dir);
        if now == n {
            return n;
        }
        n = now;
    }
}

#[test]
#[ignore = "needs a local smp-server and xftp-server: set ZAUN_LIVE_SMP, ZAUN_LIVE_XFTP, ZAUN_LIVE_XFTP_FILES"]
fn a_relay_only_file_never_reaches_the_host_and_a_kept_one_is_fetched_from_the_members_upload() {
    let (Some(smp), Some((xftp, server_files))) = (local_smp(), local_xftp()) else {
        eprintln!("ZAUN_LIVE_SMP or ZAUN_LIVE_XFTP is not set; skipping");
        return;
    };
    let run = run_dir();
    let root = owner::generate_root_key().unwrap();
    let recovery = owner::generate_recovery_key().unwrap();
    let next = crypto::next_root_hash(&recovery.public_key());
    let c = crypto::community_id(&root.public_key(), &next);
    let mut host = HostProc::init_with(&run.join("host"), &smp, Some(&xftp), c);
    let (_, host_key) = host.id();
    let (address, _) = host.start();
    let mut expected = SessionConfig::new(ExpectedHost::Key(host_key.clone()), None);
    expected.dialled = Dialled::Address(address.clone());
    let x = Some(xftp.as_str());
    let mut owner = Peer::start_with("Owner", run.join("owner"), &smp, x, session(expected));
    owner.connect(&address);
    hello(&mut owner, 90);
    let info = HostInfo::new(host_key, vec![address.clone()]);
    let owner_key = zaun_community_protocol::client::member::generate_member_key().unwrap();
    let (general, _, _) = create(&mut owner, &root, &recovery, &owner_key, &info);
    let link = invite(&mut owner, c);
    let mut a = Peer::start_with(
        "MemberA",
        run.join("a"),
        &smp,
        x,
        session(link.session_config()),
    );
    a.connect(&link.host_address);
    redeem(&mut a, &link, "MemberA");

    // A puts the file up itself and hands the host only its sender description.
    let bytes = data();
    let (sender, end) = put_up(&mut a, "relay.bin", &bytes);
    let up = declare(&mut a, c, general, &bytes, &sender, end);
    let id = up.attachment_id;
    let object = up.attachment.expect("relay-only, ready at once");
    assert_eq!(object.availability, Availability::Relay);
    assert_eq!(object.media.width, Some(640));
    let msg = post(&mut a, c, general, &[id]);
    let after_upload = settled(&server_files);
    assert!(after_upload > 0, "A's upload is on the file server");

    // The owner downloads it: a recipient of A's upload; the host uploads nothing.
    let mut peers = [&mut owner, &mut a];
    let got = download(&mut peers, 0, c, general, id);
    assert_eq!(got, bytes, "the owner's copy");
    assert_eq!(
        settled(&server_files),
        after_upload,
        "no upload by the host"
    );
    assert_eq!(host_files(&host), 0, "no byte of it ever reached the host");

    // The owner (who holds KEEP_FILES) posts a second relay-only file and keeps it: the host
    // fetches it with the description it holds, and the channel hears it is kept.
    let (sender2, end2) = put_up(peers[0], "kept.bin", &bytes[..1000]);
    let up2 = declare(peers[0], c, general, &bytes[..1000], &sender2, end2);
    post(peers[0], c, general, &[up2.attachment_id]);
    let keep = Keep {
        attachment_id: up2.attachment_id,
    };
    let sent = send(peers[0], &keep, Some(c), Some(general));
    let (_, r) = answer(&mut peers, 0, &sent, 60);
    r.decode::<Keep>().unwrap();
    wait(&mut peers, 180, "the kept file announced", |p| {
        p[1].inbox.iter().any(|(_, e)| match e {
            ClientEvent::Event(r) => matches!(&r.event, Event::AttachmentUpdated(at)
                if at.attachment_id == up2.attachment_id
                    && at.availability == Availability::Stored),
            _ => false,
        })
    });
    assert_eq!(host_files(&host), 1, "the kept file is stored at the host");

    // Deleting the relay-only file's message takes A's upload off the server.
    let before_delete = stored(&server_files);
    let body: message::Delete =
        serde_json::from_value(json!({"message_id": msg.message_id})).unwrap();
    let sent = send(peers[1], &body, Some(c), Some(general));
    let (_, r) = answer(&mut peers, 1, &sent, 60);
    r.decode::<message::Delete>().unwrap();
    wait(
        &mut peers,
        120,
        "the upload deleted from the server",
        // Every chunk of A's upload goes; the owner's (released, now kept) one stays.
        |_| stored(&server_files) == before_delete - after_upload,
    );
    eprintln!(
        "chunk files: {after_upload} after A's upload, {before_delete} before the delete, {} \
         after it",
        stored(&server_files)
    );
    for p in peers {
        p.go_offline();
    }
    host.kill();
}
