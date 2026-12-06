//! A posted attachment downloaded by two members through the real `zaun-host` process, over a
//! **local** smp-server and xftp-server only: the host puts the file on the file server once,
//! when the message carrying it is posted, and both downloads reuse that one upload.
//!
//! ```sh
//! export ZAUN_LIVE_SMP=$(scripts/local-smp/smp-server.sh start)    # smp://…@127.0.0.1:PORT
//! export ZAUN_LIVE_XFTP=$(scripts/local-smp/xftp-server.sh start)  # xftp://…@127.0.0.1:PORT
//! export ZAUN_LIVE_XFTP_FILES=$LOCAL_SIMPLEX_DIR/xftp-$XFTP_PORT/files
//! cargo test -p zaun-host --test live_files -- --ignored --nocapture
//! ```
//!
//! The proof of "once" is the file server's own storage: A's upload adds chunk files, posting
//! the message adds the host's one upload, and neither download adds any.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod e2e;

use std::path::{Path, PathBuf};

use serde_json::json;
use simplex_client::types::{self, model::ChatRef};
use zaun_community_protocol::b64;
use zaun_community_protocol::client::owner::{self, HostInfo};
use zaun_community_protocol::client::{ClientEvent, Dialled, ExpectedHost, SessionConfig};
use zaun_community_protocol::command::attachment::{self, Download, Upload};
use zaun_community_protocol::command::message;
use zaun_community_protocol::command::object::Availability;
use zaun_community_protocol::crypto;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, CommunityId};
use zaun_host::transport::TransportEvent;

use e2e::flow::{answer, create, hello, invite, redeem, send, session};
use e2e::host_proc::HostProc;
use e2e::peer::Peer;
use e2e::{local_smp, run_dir, wait};

/// `ZAUN_LIVE_XFTP` and `ZAUN_LIVE_XFTP_FILES`, refusing anything but a loopback server.
fn local_xftp() -> Option<(String, PathBuf)> {
    let xftp = std::env::var("ZAUN_LIVE_XFTP").ok()?;
    let host = xftp.rsplit_once('@').map(|(_, h)| h).unwrap_or_default();
    assert!(
        host.starts_with("127.0.0.1:"),
        "live tests only run against a local xftp-server, got {host}"
    );
    let files = std::env::var_os("ZAUN_LIVE_XFTP_FILES").expect("ZAUN_LIVE_XFTP_FILES is set");
    Some((xftp, PathBuf::from(files)))
}

/// Files the xftp-server stores, one per chunk, counted recursively.
fn stored(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| {
                let p = e.path();
                if p.is_dir() { stored(&p) } else { 1 }
            })
            .sum()
    })
}

/// The bytes of the test file: 300 KiB, not all alike.
fn data() -> Vec<u8> {
    (0..300 * 1024u32).map(|i| (i * 31 % 251) as u8).collect()
}

/// Waits for `who`'s `attachment.updated` saying `id` is stored.
fn stored_event(peers: &mut [&mut Peer], who: usize, id: AttachmentId) {
    wait(peers, 120, "attachment.updated stored", |p| {
        p[who].inbox.iter().any(|(_, e)| match e {
            ClientEvent::Event(r) => matches!(&r.event, Event::AttachmentUpdated(a)
                if a.attachment_id == id && a.availability == Availability::Stored),
            _ => false,
        })
    });
}

/// `attachment.download` by `peers[who]`, then the file the host sends, fetched: its bytes.
fn download(
    peers: &mut [&mut Peer],
    who: usize,
    c: CommunityId,
    ch: ChannelId,
    id: AttachmentId,
) -> Vec<u8> {
    let body = Download { attachment_id: id };
    let sent = send(peers[who], &body, Some(c), Some(ch));
    let (_, r) = answer(peers, who, &sent, 60);
    r.decode::<Download>()
        .unwrap_or_else(|e| panic!("attachment.download: {e:?}"));
    let caption = attachment::caption(id);
    wait(peers, 120, "the host's file offer", |p| {
        p[who].files.iter().any(|(_, e)| {
            matches!(e, TransportEvent::FileOffered { caption: got, .. } if *got == caption)
        })
    });
    let item = peers[who]
        .files
        .iter()
        .find_map(|(_, e)| match e {
            TransportEvent::FileOffered {
                item, caption: got, ..
            } if *got == caption => Some(*item),
            _ => None,
        })
        .unwrap();
    let friend = peers[who].friend;
    peers[who]
        .client
        .request(types::Request::ReceiveFile {
            chat: ChatRef::Direct(friend),
            item,
        })
        .unwrap();
    wait(peers, 180, "the file to arrive", |p| {
        p[who].files.iter().any(
            |(_, e)| matches!(e, TransportEvent::FileArrived { item: got, .. } if *got == item),
        )
    });
    let path = peers[who]
        .files
        .iter()
        .find_map(|(_, e)| match e {
            TransportEvent::FileArrived {
                item: got, path, ..
            } if *got == item => Some(path.clone()),
            _ => None,
        })
        .unwrap();
    std::fs::read(path).unwrap()
}

#[test]
#[ignore = "needs a local smp-server and xftp-server: set ZAUN_LIVE_SMP, ZAUN_LIVE_XFTP, ZAUN_LIVE_XFTP_FILES"]
fn two_members_download_one_attachment_from_a_single_host_upload() {
    let (Some(smp), Some((xftp, server_files))) = (local_smp(), local_xftp()) else {
        eprintln!("ZAUN_LIVE_SMP or ZAUN_LIVE_XFTP is not set; skipping");
        return;
    };
    let run = run_dir();
    let root = owner::generate_root_key().unwrap();
    let recovery = owner::generate_recovery_key().unwrap();
    let next = crypto::next_root_hash(&recovery.public_key());
    let community = crypto::community_id(&root.public_key(), &next);
    let mut host = HostProc::init_with(&run.join("host"), &smp, Some(&xftp), community);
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
    let link = invite(&mut owner, community);
    let mut members = Vec::new();
    for (name, dir) in [("MemberA", "a"), ("MemberB", "b")] {
        let cfg = session(link.session_config());
        let mut m = Peer::start_with(name, run.join(dir), &smp, x, cfg);
        m.connect(&link.host_address);
        redeem(&mut m, &link, name);
        members.push(m);
    }
    let (mut b, mut a) = (members.pop().unwrap(), members.pop().unwrap());

    // A declares the file, sends it, and posts it once the host has it.
    let bytes = data();
    let path = a.dir.join("picture.bin");
    std::fs::write(&path, &bytes).unwrap();
    let upload: Upload = serde_json::from_value(json!({
        "name": "picture.bin",
        "size": bytes.len(),
        "mime": "application/octet-stream",
        "sha3_256": b64::encode(&crypto::content_hash(&bytes)),
    }))
    .unwrap();
    let sent = send(&mut a, &upload, Some(community), Some(general));
    let (_, r) = answer(&mut [&mut a], 0, &sent, 60);
    let id = r.decode::<Upload>().unwrap().attachment_id;
    let friend = a.friend;
    a.client
        .request(types::Request::SendFile {
            chat: ChatRef::Direct(friend),
            path,
            kind: types::FileKind::File,
            preview: None,
            duration: None,
            text: attachment::caption(id),
        })
        .unwrap();
    stored_event(&mut [&mut a], 0, id);
    let after_member_upload = stored(&server_files);
    assert!(after_member_upload > 0, "A's upload is on the file server");
    let post: message::Send = serde_json::from_value(json!({
        "content": "a picture",
        "attachments": [id],
    }))
    .unwrap();
    let sent = send(&mut a, &post, Some(community), Some(general));
    let (_, r) = answer(&mut [&mut a], 0, &sent, 60);
    r.decode::<message::Send>().unwrap();

    // Posted: the host puts its copy up before anyone downloads it.
    let mut peers = [&mut owner, &mut a, &mut b];
    wait(&mut peers, 120, "the host's upload", |_| {
        stored(&server_files) > after_member_upload
    });
    // Until the count holds still for two seconds: every chunk landed.
    let mut after_post = stored(&server_files);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let now = stored(&server_files);
        if now == after_post {
            break;
        }
        after_post = now;
    }

    // B downloads: no new upload.
    let got_b = download(&mut peers, 2, community, general, id);
    assert_eq!(got_b, bytes, "B's copy");
    let after_first = stored(&server_files);
    assert_eq!(
        after_first, after_post,
        "the first download reused the host's upload made at post time"
    );

    // The owner downloads the same attachment: no new upload.
    let got_owner = download(&mut peers, 0, community, general, id);
    assert_eq!(got_owner, bytes, "the owner's copy");
    let after_second = stored(&server_files);
    assert_eq!(
        after_second, after_first,
        "the second download reused the host's upload"
    );
    eprintln!(
        "chunk files on the server: {after_member_upload} after A's upload, {after_post} after \
         the post, {after_first} after B's download, {after_second} after the owner's"
    );

    for p in peers {
        p.go_offline();
    }
    host.kill();
}
