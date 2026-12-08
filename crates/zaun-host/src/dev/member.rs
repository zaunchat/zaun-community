//! [`DevMember`]: one test member's connection — the envelopes it sends, the frames it reads
//! back, and the sequences it acknowledges.

use std::collections::BTreeMap;

use crossbeam_channel::Sender;
use serde_json::{Value, json};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::framing::{FragId, Inbound as Frame, Pushed, Reassembler};
use zaun_community_protocol::framing::{classify, encode};
use zaun_community_protocol::ids::{CommunityId, RequestId};

use crate::prelude::*;

/// The largest frame message a member sends.
const FRAME_MAX: usize = 13_124;

/// One test member.
#[allow(missing_debug_implementations)]
pub struct DevMember {
    /// "you" or "tester".
    pub name: String,
    /// Its friend id on the dev port.
    pub friend: i64,
    /// Its member key.
    pub key: SecretKey,
    /// Its member id (base64url), once in the community.
    pub member_id: Option<String>,
    /// Responses not yet taken.
    pub responses: Vec<Value>,
    events: Sender<TransportEvent>,
    reasm: Reassembler,
    /// Highest member-stream sequence seen, and whether it was acknowledged.
    member_seq: (u64, bool),
    /// Highest sequence seen per channel, and whether it was acknowledged.
    channel_seqs: BTreeMap<String, (u64, bool)>,
}

/// What a frame held, once whole.
#[derive(Debug)]
pub enum Received {
    /// Nothing yet (a fragment), or nothing for the session.
    Nothing,
    /// A response, kept in [`DevMember::responses`].
    Response,
    /// Events this member sees.
    Events(Vec<Value>),
}

impl DevMember {
    /// A member connected as `friend`.
    ///
    /// # Errors
    /// [`HostError::Dev`] when no key can be made.
    pub fn new(name: &str, friend: i64, events: Sender<TransportEvent>) -> Result<Self, HostError> {
        let key = SecretKey::generate().map_err(|e| HostError::Dev(e.to_string()))?;
        drop(events.send(TransportEvent::Opened(friend, true)));
        Ok(Self {
            name: name.to_owned(),
            friend,
            key,
            member_id: None,
            responses: Vec::new(),
            events,
            reasm: Reassembler::new(),
            member_seq: (0, true),
            channel_seqs: BTreeMap::new(),
        })
    }

    /// Sends request `kind` with `body`; its request id.
    ///
    /// # Errors
    /// [`HostError::Dev`] when the request cannot be framed or the host stopped.
    pub fn send(
        &self,
        kind: &str,
        community: Option<CommunityId>,
        channel: Option<&str>,
        body: &Value,
    ) -> Result<RequestId, HostError> {
        let rid = RequestId::random().map_err(|e| HostError::Dev(e.to_string()))?;
        let mut env = json!({"v": 1, "type": kind, "request_id": rid,
            "community_id": community, "body": body});
        if let Some(ch) = channel {
            env["channel_id"] = json!(ch);
        }
        let frag = FragId::random().map_err(|e| HostError::Dev(e.to_string()))?;
        let messages = encode(&env.to_string(), FRAME_MAX, frag)
            .map_err(|e| HostError::Dev(format!("{kind}: {e}")))?
            .into_messages();
        for text in messages {
            self.events
                .send(TransportEvent::Frame(self.friend, text))
                .map_err(|_| HostError::EngineStopped)?;
        }
        Ok(rid)
    }

    /// Reads one frame the host sent this member.
    pub fn receive(&mut self, text: &str) -> Received {
        let json = match classify(text) {
            Frame::Whole(j) => j.to_owned(),
            Frame::Fragment(f) => match self.reasm.push(f, 0) {
                Pushed::Complete(j) => j,
                _ => return Received::Nothing,
            },
            _ => return Received::Nothing,
        };
        let Ok(v) = serde_json::from_str::<Value>(&json) else {
            return Received::Nothing;
        };
        let events = match v["type"].as_str() {
            Some("response") => {
                self.responses.push(v);
                return Received::Response;
            }
            Some("events") => v["body"]["events"].as_array().cloned().unwrap_or_default(),
            _ => vec![v],
        };
        for e in &events {
            self.saw(e);
        }
        Received::Events(events)
    }

    /// Takes the response to `rid`, when it came.
    pub fn take_response(&mut self, rid: &Value) -> Option<Value> {
        let i = self
            .responses
            .iter()
            .position(|r| r["request_id"] == *rid)?;
        Some(self.responses.remove(i))
    }

    fn saw(&mut self, e: &Value) {
        let Some(seq) = e["sequence"].as_u64() else {
            return;
        };
        let slot = match (e["stream"].as_str(), e["channel_id"].as_str()) {
            (Some("member"), _) => &mut self.member_seq,
            (Some("channel"), Some(ch)) => self.channel_seqs.entry(ch.to_owned()).or_default(),
            _ => return,
        };
        if seq > slot.0 {
            *slot = (seq, false);
        }
    }

    /// Acknowledges what was seen since the last call (`sync.ack`, which is not answered).
    pub fn ack(&mut self, community: Option<CommunityId>) {
        let fresh = !self.member_seq.1 || self.channel_seqs.values().any(|s| !s.1);
        if !fresh || community.is_none() {
            return;
        }
        self.member_seq.1 = true;
        let channels: Vec<Value> = self
            .channel_seqs
            .iter_mut()
            .map(|(id, s)| {
                s.1 = true;
                json!({"channel_id": id, "seq": s.0})
            })
            .collect();
        let body = json!({"member": self.member_seq.0, "channels": channels});
        drop(self.send("sync.ack", community, None, &body));
    }
}
