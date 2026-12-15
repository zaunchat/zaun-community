//! Shared fixture for the `client_*` tests: fixed keys, the genesis community, sessions and
//! event envelopes. The fake host is in `client_host.rs`, which re-exports this file; tests
//! use that one with `use crate::client_host as fixture;`.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::client::owner::{self, DescriptorContent, Genesis, HostInfo};
use zaun_community_protocol::client::{ClientEvent, Dialled, ExpectedHost, Session, SessionConfig};
use zaun_community_protocol::command::message;
use zaun_community_protocol::crypto::{SECRET_KEY_LEN, SecretKey};
use zaun_community_protocol::framing::{self, FragId};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, RequestId};

/// 2026-11-24T00:00:00Z in ms.
pub const NOW: u64 = 1_795_478_400_000;
pub const ROOT: u8 = 0x10;
pub const ROOT2: u8 = 0x11;
pub const HOST: u8 = 0x20;
pub const MEMBER: u8 = 0x30;
pub const OTHER: u8 = 0x40;
pub const BUDGET: usize = 12_000;
/// The host's address in the fixture delegation.
pub const ADDRESS: &str = "simplex:/contact#/?v=2-7&smp=test";

pub fn key(fill: u8) -> SecretKey {
    SecretKey::from_bytes(&[fill; SECRET_KEY_LEN])
}

pub fn host_info() -> HostInfo {
    HostInfo::new(key(HOST).public_key(), vec![ADDRESS.into()])
}

pub fn make_genesis() -> Genesis {
    let content = DescriptorContent::new("Zaun Test");
    owner::genesis(
        &key(ROOT),
        &key(ROOT2).public_key(),
        &key(MEMBER).public_key(),
        content,
        &host_info(),
        NOW,
    )
    .unwrap()
}

pub fn member_id() -> MemberId {
    MemberId::from_bytes([7; 16])
}

/// A session expecting the fixture host, targeting `community`, dialled at its address.
pub fn session(community: Option<CommunityId>) -> Session {
    Session::new(config(community))
}

/// The configuration of [`session`].
pub fn config(community: Option<CommunityId>) -> SessionConfig {
    let mut config = SessionConfig::new(ExpectedHost::Key(key(HOST).public_key()), community);
    config.dialled = Dialled::Address(ADDRESS.into());
    // Exact delays: the jitter has tests of its own (`client_backoff.rs`).
    config.retry = zaun_community_protocol::client::RetryPolicy::EXACT;
    config
}

/// Frames an envelope as the host would.
pub fn frame(json: &str, budget: usize) -> Vec<String> {
    framing::encode(json, budget, FragId::random().unwrap())
        .unwrap()
        .into_messages()
}

/// Feeds texts in order and collects the events.
pub fn feed(session: &mut Session, texts: Vec<String>, now: u64) -> Vec<ClientEvent> {
    texts
        .into_iter()
        .flat_map(|t| session.receive(&t, now))
        .collect()
}

/// An event envelope's JSON. `sequence` is omitted for the live stream.
pub fn event_value(
    community: CommunityId,
    stream: &str,
    seq: Option<u64>,
    channel: Option<&str>,
    kind: &str,
    body: Value,
) -> Value {
    let mut v = json!({
        "v": 1, "type": kind, "community_id": community, "stream": stream,
        "timestamp": NOW, "actor_id": null, "body": body,
    });
    if let Some(seq) = seq {
        v["sequence"] = json!(seq);
    }
    if let Some(c) = channel {
        v["channel_id"] = json!(c);
    }
    v
}

/// A `role.deleted` member-stream event with sequence `seq`.
pub fn member_event(community: CommunityId, seq: u64) -> Value {
    let body = json!({ "role_id": "AQEBAQEBAQEBAQEBAQEBAQ" });
    event_value(community, "member", Some(seq), None, "role.deleted", body)
}

pub fn whole(value: &Value) -> Vec<String> {
    frame(&value.to_string(), BUDGET)
}

/// The sequences of the applied events, in order.
pub fn sequences(events: &[ClientEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|e| match e {
            ClientEvent::Event(r) => r.envelope.sequence,
            _ => None,
        })
        .collect()
}

/// Sends a `message.send` in a fixed channel.
pub fn send_message(s: &mut Session, genesis_id: CommunityId, now: u64) -> RequestId {
    let body = message::Send {
        components: Vec::new(),
        sticker_ids: Vec::new(),
        flags: None,
        content: "hello".into(),
        reply_to: None,
        mentions: None,
        attachments: vec![],
        embeds: Vec::new(),
        sealed: None,
    };
    let channel = ChannelId::from_bytes([3; 16]);
    s.send(&body, Some(genesis_id), Some(channel), now).unwrap()
}

/// Queued texts except `sync.ack`s (which the 30 s rule adds on its own).
pub fn commands(s: &mut Session) -> Vec<String> {
    s.drain_transmit()
        .into_iter()
        .filter(|t| !t.contains("\"sync.ack\""))
        .collect()
}
