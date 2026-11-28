//! One client connection: builds envelopes, frames them, and parses what the host sends.

use serde_json::{Value, json};
use zaun_community_engine::transport::{Inbound, TransportRef};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::framing::{
    FragId, Inbound as Frame, Pushed, Reassembler, classify, encode,
};
use zaun_community_protocol::ids::{
    Challenge, ChannelId, CommunityId, HostId, MemberId, RequestId,
};

use super::{Net, T0};

/// A client and everything it received.
pub struct Client {
    pub tref: TransportRef,
    pub key: SecretKey,
    reasm: Reassembler,
    /// Response envelopes not yet taken by [`Client::call`].
    pub responses: Vec<Value>,
    /// Event envelopes received (batches flattened), in order.
    pub events: Vec<Value>,
    /// Transport messages received (fragments counted one by one).
    pub messages: usize,
    /// Non-protocol texts received.
    pub notices: Vec<String>,
    pub challenge: Option<Challenge>,
    pub host_id: Option<HostId>,
    pub community: Option<CommunityId>,
    pub member: Option<MemberId>,
}

/// The `body` of a successful response; panics with the error otherwise.
pub fn ok(resp: &Value) -> Value {
    assert_eq!(resp["ok"], true, "expected success, got {resp}");
    resp["body"].clone()
}

/// The `error.code` of a failed response.
pub fn code(resp: &Value) -> String {
    assert_eq!(resp["ok"], false, "expected an error, got {resp}");
    resp["error"]["code"].as_str().unwrap().to_owned()
}

impl Client {
    pub fn new(name: &str) -> Self {
        Self {
            tref: TransportRef(name.to_owned()),
            key: SecretKey::generate().unwrap(),
            reasm: Reassembler::new(),
            responses: Vec::new(),
            events: Vec::new(),
            messages: 0,
            notices: Vec::new(),
            challenge: None,
            host_id: None,
            community: None,
            member: None,
        }
    }

    /// Sends raw envelope text, framed for the host's budget.
    pub fn send_text(&mut self, net: &mut Net, json: &str) {
        let frag = FragId::random().unwrap();
        for text in encode(json, net.config.text_budget, frag)
            .unwrap()
            .into_messages()
        {
            net.feed(Inbound::Text(self.tref.clone(), text));
        }
        self.pull(net);
    }

    /// The envelope text of a command.
    pub fn envelope(
        &self,
        kind: &str,
        rid: RequestId,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        body: &Value,
    ) -> String {
        let mut env = json!({ "v": 1, "type": kind, "request_id": rid, "community_id": community, "body": body });
        if let Some(ch) = channel {
            env["channel_id"] = json!(ch);
        }
        env.to_string()
    }

    /// Sends a command with `request_id` and returns its response.
    pub fn call_with(
        &mut self,
        net: &mut Net,
        kind: &str,
        rid: RequestId,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        body: &Value,
    ) -> Value {
        let text = self.envelope(kind, rid, community, channel, body);
        self.send_text(net, &text);
        self.take_response(rid)
            .unwrap_or_else(|| panic!("no response to {kind}"))
    }

    /// Sends a command in the client's community and returns its response.
    pub fn call(
        &mut self,
        net: &mut Net,
        kind: &str,
        channel: Option<ChannelId>,
        body: Value,
    ) -> Value {
        let community = self.community;
        self.call_with(
            net,
            kind,
            RequestId::random().unwrap(),
            community,
            channel,
            &body,
        )
    }

    /// Removes and returns the response to `rid`.
    pub fn take_response(&mut self, rid: RequestId) -> Option<Value> {
        let wanted = json!(rid);
        let i = self
            .responses
            .iter()
            .position(|r| r["request_id"] == wanted)?;
        Some(self.responses.remove(i))
    }

    /// Reads everything the host sent to this client.
    pub fn pull(&mut self, net: &mut Net) {
        for text in net.transport.take_for(&self.tref) {
            self.messages += 1;
            let json = match classify(&text) {
                Frame::Whole(j) => j.to_owned(),
                Frame::Fragment(f) => match self.reasm.push(f, T0) {
                    Pushed::Complete(j) => j,
                    _ => continue,
                },
                Frame::NotProtocol => {
                    self.notices.push(text.clone());
                    continue;
                }
                other => panic!("unexpected frame {other:?}"),
            };
            let v: Value = serde_json::from_str(&json).unwrap();
            match v["type"].as_str() {
                Some("response") => self.responses.push(v),
                Some("events") => self
                    .events
                    .extend(v["body"]["events"].as_array().unwrap().iter().cloned()),
                _ => self.events.push(v),
            }
        }
    }
}
