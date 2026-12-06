//! Protocol steps over the live transport, with the protocol crate's own client helpers:
//! hello, `community.create`, `invite.create`, `invite.redeem`, `message.send`.

use serde_json::json;
use zaun_community_protocol::client::member::{self, InvitePayload};
use zaun_community_protocol::client::owner::{self, DescriptorContent, HostInfo};
use zaun_community_protocol::client::{Response, Session, SessionConfig, SessionState};
use zaun_community_protocol::command::{Body, community, invite, message};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{ChannelId, CommunityId, RequestId};

use super::peer::Peer;
use super::{check_inbox, now_ms, response, wait};

/// A session with the transport's real text budget (7 673 B), not the crate default.
pub fn session(mut config: SessionConfig) -> Session {
    config.text_budget = zaun_host::budget::TEXT_BUDGET;
    Session::new(config)
}

/// A command on its way: its id, the send time and the transport texts it took.
pub struct Sent {
    pub id: RequestId,
    pub at: u64,
    pub texts: Vec<String>,
}

/// `session.hello`, then waits (≤ `secs`) for the verified welcome. Returns the ms taken.
pub fn hello(peer: &mut Peer, secs: u64) -> u64 {
    let t0 = now_ms();
    peer.session.hello(t0).unwrap();
    peer.flush();
    wait(&mut [peer], secs, "the welcome", |p| {
        check_inbox(p[0]);
        p[0].session.state() == &SessionState::Ready
    });
    now_ms() - t0
}

/// Sends `body` through the session and flushes it at once.
pub fn send<B: Body>(
    peer: &mut Peer,
    body: &B,
    community: Option<CommunityId>,
    channel: Option<ChannelId>,
) -> Sent {
    let id = peer
        .session
        .send(body, community, channel, now_ms())
        .unwrap();
    let (at, texts) = peer.flush();
    Sent { id, at, texts }
}

/// Waits (pumping every peer) for the response to `sent` on `peers[who]`.
pub fn answer(peers: &mut [&mut Peer], who: usize, sent: &Sent, secs: u64) -> (u64, Response) {
    let what = format!("the response to {}", peers[who].name);
    wait(peers, secs, &what, |p| response(p[who], sent.id).is_some());
    response(peers[who], sent.id).unwrap()
}

/// The owner's genesis, delegated to `host`, and `community.create`. Returns the general
/// channel, the round trip in ms and the transport texts the command took.
pub fn create(
    owner: &mut Peer,
    root: &SecretKey,
    recovery: &SecretKey,
    key: &SecretKey,
    host: &HostInfo,
) -> (ChannelId, u64, usize) {
    let challenge = owner.session.host_challenge().unwrap();
    let content = DescriptorContent::new("Zaun live test");
    let (recovery, key_pk) = (recovery.public_key(), key.public_key());
    let genesis = owner::genesis(root, &recovery, &key_pk, content, host, now_ms()).unwrap();
    let body = owner::create_body(&genesis, key, challenge, "Owner", now_ms()).unwrap();
    let sent = send(owner, &body, Some(genesis.community_id()), None);
    let (at, r) = answer(&mut [owner], 0, &sent, 120);
    let created = r
        .decode::<community::Create>()
        .unwrap_or_else(|e| panic!("create: {e:?}"));
    assert_eq!(
        owner.session.binding().map(|b| b.community_id),
        Some(genesis.community_id())
    );
    let general = created.cursors.channels[0].channel_id;
    (general, at - sent.at, sent.texts.len())
}

/// `invite.create` (unlimited, no expiry); returns the parsed link.
pub fn invite(owner: &mut Peer, community: CommunityId) -> InvitePayload {
    let body: invite::Create =
        serde_json::from_value(json!({ "max_uses": 0, "expires_in_s": null })).unwrap();
    let sent = send(owner, &body, Some(community), None);
    let (_, r) = answer(&mut [owner], 0, &sent, 60);
    let created = r
        .decode::<invite::Create>()
        .unwrap_or_else(|e| panic!("invite: {e:?}"));
    InvitePayload::parse(created.link.expose()).unwrap()
}

/// Hello on a connected peer, then `invite.redeem` with a fresh member key.
pub fn redeem(peer: &mut Peer, link: &InvitePayload, name: &str) -> u64 {
    hello(peer, 90);
    let key = member::generate_member_key().unwrap();
    let challenge = peer.session.host_challenge().unwrap();
    let body = member::redeem_body(link, &key, challenge, name, now_ms()).unwrap();
    let sent = send(peer, &body, Some(link.community_id), None);
    let (at, r) = answer(&mut [peer], 0, &sent, 90);
    r.decode::<invite::Redeem>()
        .unwrap_or_else(|e| panic!("redeem: {e:?}"));
    at - sent.at
}

/// `message.send` of `content` in `channel`.
pub fn post(peer: &mut Peer, community: CommunityId, channel: ChannelId, content: &str) -> Sent {
    let body: message::Send = serde_json::from_value(json!({ "content": content })).unwrap();
    send(peer, &body, Some(community), Some(channel))
}

/// The `message.send` result of `r`.
pub fn sent_ok(r: &Response) -> message::Sent {
    r.decode::<message::Send>()
        .unwrap_or_else(|e| panic!("message.send: {e:?}"))
}
