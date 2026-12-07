//! Attachment helpers for the live tests: the local file server, its stored chunks, and a
//! download through the host.

use std::path::{Path, PathBuf};

use simplex_client::types::{self, model::ChatRef};
use zaun_community_protocol::client::ClientEvent;
use zaun_community_protocol::command::attachment::{self, Download};
use zaun_community_protocol::command::object::Availability;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, CommunityId};
use zaun_host::transport::TransportEvent;

use super::flow::{answer, send};
use super::peer::Peer;
use super::wait;

/// `ZAUN_LIVE_XFTP` and `ZAUN_LIVE_XFTP_FILES`, refusing anything but a loopback server.
pub fn local_xftp() -> Option<(String, PathBuf)> {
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
pub fn stored(dir: &Path) -> usize {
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
pub fn data() -> Vec<u8> {
    (0..300 * 1024u32).map(|i| (i * 31 % 251) as u8).collect()
}

/// Waits for `who`'s `attachment.updated` saying `id` is stored.
pub fn stored_event(peers: &mut [&mut Peer], who: usize, id: AttachmentId) {
    wait(peers, 120, "attachment.updated stored", |p| {
        p[who].inbox.iter().any(|(_, e)| match e {
            ClientEvent::Event(r) => matches!(&r.event, Event::AttachmentUpdated(a)
                if a.attachment_id == id && a.availability == Availability::Stored),
            _ => false,
        })
    });
}

/// `attachment.download` by `peers[who]`, then the file the host sends, fetched: its bytes.
pub fn download(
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
