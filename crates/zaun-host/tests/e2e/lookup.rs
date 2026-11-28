//! Lookups in what a participant received: responses, `message.created` events and raw
//! envelopes (the session drops duplicate responses, so replays are checked on raw texts).

use serde_json::Value;
use zaun_community_protocol::client::{ClientEvent, Response};
use zaun_community_protocol::event::{Event, MessageCreated};
use zaun_community_protocol::framing;
use zaun_community_protocol::ids::RequestId;

use super::peer::Peer;

/// The response to `id` and its arrival time.
pub fn response(peer: &Peer, id: RequestId) -> Option<(u64, Response)> {
    peer.inbox.iter().find_map(|(at, e)| match e {
        ClientEvent::Response(r) if r.request_id == id => Some((*at, r.clone())),
        _ => None,
    })
}

/// Every `message.created` received: arrival, channel sequence, body.
pub fn created(peer: &Peer) -> Vec<(u64, u64, MessageCreated)> {
    peer.inbox
        .iter()
        .filter_map(|(at, e)| match e {
            ClientEvent::Event(r) => match &r.event {
                Event::MessageCreated(m) => {
                    Some((*at, r.envelope.sequence.unwrap_or(0), m.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// `message.created` events carrying `content`.
pub fn created_with(peer: &Peer, content: &str) -> Vec<(u64, u64, MessageCreated)> {
    created(peer)
        .into_iter()
        .filter(|(_, _, m)| m.content == content)
        .collect()
}

/// The envelope of a whole (unfragmented) frame.
fn whole(text: &str) -> Option<Value> {
    match framing::classify(text) {
        framing::Inbound::Whole(json) => serde_json::from_str(json).ok(),
        _ => None,
    }
}

/// Whole envelopes in `texts` from `since` on.
fn envelopes(texts: &[(u64, String)], since: u64) -> impl Iterator<Item = Value> + '_ {
    texts
        .iter()
        .filter(move |(at, _)| *at >= since)
        .filter_map(|(_, t)| whole(t))
}

/// The raw texts of whole responses to `id` received (duplicates included).
pub fn raw_responses(peer: &Peer, id: RequestId) -> Vec<String> {
    let want = serde_json::to_value(id).unwrap();
    peer.raw_in
        .iter()
        .filter(|(_, t)| {
            whole(t).is_some_and(|v| v["type"] == "response" && v["request_id"] == want)
        })
        .map(|(_, t)| t.clone())
        .collect()
}

/// Error responses with `code` to `id` received from `since` on.
pub fn raw_errors(peer: &Peer, since: u64, code: &str, id: RequestId) -> usize {
    let want = serde_json::to_value(id).unwrap();
    envelopes(&peer.raw_in, since)
        .filter(|v| v["request_id"] == want && v["error"]["code"] == code)
        .count()
}

/// Commands of type `kind` sent from `since` on.
pub fn raw_sent(peer: &Peer, since: u64, kind: &str) -> usize {
    envelopes(&peer.raw_out, since)
        .filter(|v| v["type"] == kind)
        .count()
}
