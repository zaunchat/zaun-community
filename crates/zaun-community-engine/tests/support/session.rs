//! Session-level helpers of the test client: hello, create, redeem, ack.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use zaun_community_protocol::ids::{CommunityId, Nonce, RequestId};
use zaun_community_protocol::signed::Purpose;

use super::Net;
use super::client::{Client, ok};
use super::genesis::{Genesis, genesis, registration};

impl Client {
    /// `session.hello`; stores the challenge. Returns the welcome body.
    pub fn hello(&mut self, net: &mut Net, community: Option<CommunityId>) -> Value {
        self.hello_with(net, community, &["frag"])
    }

    /// [`Client::hello`] offering `capabilities`.
    pub fn hello_with(
        &mut self,
        net: &mut Net,
        community: Option<CommunityId>,
        capabilities: &[&str],
    ) -> Value {
        let body = json!({
            "versions": { "min": 1, "max": 1 },
            "client_nonce": Nonce::random().unwrap(),
            "capabilities": capabilities,
            "community_id": community,
        });
        let welcome = ok(&self.call_with(
            net,
            "session.hello",
            RequestId::random().unwrap(),
            self.community,
            None,
            &body,
        ));
        self.challenge = Some(serde_json::from_value(welcome["host_challenge"].clone()).unwrap());
        self.host_id = Some(serde_json::from_value(welcome["host_id"].clone()).unwrap());
        welcome
    }

    /// Hello, then `community.create` as owner. Returns the genesis and the response body.
    pub fn create(&mut self, net: &mut Net, name: &str) -> (Genesis, Value) {
        self.hello(net, None);
        let g = genesis(
            &net.host_public_key(),
            &self.key.public_key(),
            name,
            net.clock_now(),
        );
        let reg = registration(
            &self.key,
            Purpose::CreateCommunity,
            g.community_id,
            self.host_id.unwrap(),
            self.challenge.unwrap(),
            net.clock_now(),
        );
        let body = json!({
            "descriptor": g.descriptor, "delegation": g.delegation,
            "member_public_key": self.key.public_key(), "registration": reg,
            "profile": { "display_name": format!("{name} owner") },
        });
        let resp = ok(&self.call_with(
            net,
            "community.create",
            RequestId::random().unwrap(),
            Some(g.community_id),
            None,
            &body,
        ));
        self.community = Some(g.community_id);
        self.member = Some(serde_json::from_value(resp["member_id"].clone()).unwrap());
        (g, resp)
    }

    /// Hello, then `invite.redeem` with `secret`. Returns the raw response.
    pub fn redeem(
        &mut self,
        net: &mut Net,
        community: CommunityId,
        secret: &str,
        name: &str,
    ) -> Value {
        self.hello(net, Some(community));
        let reg = registration(
            &self.key,
            Purpose::JoinByInvitation,
            community,
            self.host_id.unwrap(),
            self.challenge.unwrap(),
            net.clock_now(),
        );
        let body = json!({
            "invite_secret": secret, "member_public_key": self.key.public_key(),
            "registration": reg, "profile": { "display_name": name },
        });
        let resp = self.call_with(
            net,
            "invite.redeem",
            RequestId::random().unwrap(),
            Some(community),
            None,
            &body,
        );
        if resp["ok"] == true {
            self.community = Some(community);
            self.member = Some(serde_json::from_value(resp["body"]["member_id"].clone()).unwrap());
        }
        resp
    }

    /// Events of type `kind` received so far.
    pub fn events_of(&self, kind: &str) -> Vec<Value> {
        self.events
            .iter()
            .filter(|e| e["type"] == kind)
            .cloned()
            .collect()
    }

    /// Acknowledges the highest sequences received per stream.
    pub fn ack(&mut self, net: &mut Net) -> Value {
        let mut member = 0;
        let mut channels: BTreeMap<String, u64> = BTreeMap::new();
        for e in &self.events {
            let seq = e["sequence"].as_u64().unwrap_or(0);
            match e["stream"].as_str() {
                Some("member") => member = member.max(seq),
                Some("channel") => {
                    let ch = e["channel_id"].as_str().unwrap().to_owned();
                    let entry = channels.entry(ch).or_insert(0);
                    *entry = (*entry).max(seq);
                }
                _ => {}
            }
        }
        let channels: Vec<Value> = channels
            .into_iter()
            .map(|(c, s)| json!({ "channel_id": c, "seq": s }))
            .collect();
        // A successful ack is not answered (§10.5): no response is `{ok: true}`.
        let rid = RequestId::random().unwrap();
        let body = json!({ "member": member, "channels": channels });
        let text = self.envelope("sync.ack", rid, self.community, None, &body);
        self.send_text(net, &text);
        self.take_response(rid)
            .unwrap_or_else(|| json!({ "ok": true, "body": {} }))
    }
}

impl Net {
    /// The clock's current time.
    pub fn clock_now(&self) -> u64 {
        use zaun_community_engine::clock::Clock;
        self.clock.now_ms()
    }
}

/// The invite secret inside a `zaun://join/…` link (§8.6 `InvitePayload`).
pub fn secret_of(link: &str) -> String {
    let payload =
        zaun_community_protocol::b64::decode(link.strip_prefix("zaun://join/").unwrap()).unwrap();
    let addr_len = u32::from_be_bytes(payload[65..69].try_into().unwrap()) as usize;
    let at = 69 + addr_len;
    zaun_community_protocol::b64::encode(&payload[at..at + 32])
}
