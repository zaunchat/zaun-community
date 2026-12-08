//! The community owner over the fake SimpleX port, for end-to-end tests of the pipeline.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use serde_json::{Value, json};
use zaun_community_engine::clock::Clock;
use zaun_community_engine::{Engine, EngineConfig};
use zaun_community_protocol::client::owner::{DescriptorContent, HostInfo, create_body, genesis};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::framing::{
    FragId, Inbound as Frame, Pushed, Reassembler, classify, encode,
};
use zaun_community_protocol::ids::{CommunityId, Nonce, RequestId};

use super::Pipeline;
use super::fakes::{Call, FakePort};
use crate::files::Files;
use crate::log::{Level, Logger};
use crate::transport::TransportEvent;

pub(super) const WAIT: Duration = Duration::from_secs(20);
/// Polls of [`STEP`] before giving up (about [`WAIT`]).
pub(super) const POLLS: u32 = 200;
pub(super) const STEP: Duration = Duration::from_millis(100);
pub(super) const FRIEND: i64 = 5;

/// The owner, over the fake SimpleX port.
pub(super) struct Owner {
    pub(super) events: Sender<TransportEvent>,
    pub(super) calls: Receiver<Call>,
    pub(super) reasm: Reassembler,
    pub(super) responses: Vec<Value>,
    pub(super) received: Vec<Value>,
    pub(super) community: Option<CommunityId>,
}

impl Owner {
    pub(super) fn send(&mut self, kind: &str, channel: Option<&str>, body: &Value) -> RequestId {
        self.send_as(FRIEND, kind, channel, body)
    }

    /// Sends a command over contact `friend`: another member on the same fake port. What
    /// the host sends that contact is read by [`Owner::pump`] too, but only its responses
    /// are kept.
    pub(super) fn send_as(
        &mut self,
        friend: i64,
        kind: &str,
        channel: Option<&str>,
        body: &Value,
    ) -> RequestId {
        let rid = RequestId::random().unwrap();
        let mut env = json!({"v": 1, "type": kind, "request_id": rid,
            "community_id": self.community, "body": body});
        if let Some(ch) = channel {
            env["channel_id"] = json!(ch);
        }
        let messages = encode(&env.to_string(), 13_124, FragId::random().unwrap())
            .unwrap()
            .into_messages();
        for text in messages {
            self.events
                .send(TransportEvent::Frame(friend, text))
                .unwrap();
        }
        rid
    }

    /// Reads what the host sent, waiting at most `wait` for the next message.
    pub(super) fn pump(&mut self, wait: Duration) -> bool {
        let Ok(call) = self.calls.recv_timeout(wait) else {
            return false;
        };
        let Call::Send(friend, text) = call else {
            return true;
        };
        let json = match classify(&text) {
            Frame::Whole(j) => j.to_owned(),
            Frame::Fragment(f) => match self.reasm.push(f, 0) {
                Pushed::Complete(j) => j,
                _ => return true,
            },
            _ => return true,
        };
        let v: Value = serde_json::from_str(&json).unwrap();
        match v["type"].as_str() {
            Some("response") => self.responses.push(v),
            // Another contact's events are not the owner's.
            _ if friend != FRIEND => {}
            Some("events") => self
                .received
                .extend(v["body"]["events"].as_array().unwrap().iter().cloned()),
            _ => self.received.push(v),
        }
        true
    }

    pub(super) fn call(&mut self, kind: &str, channel: Option<&str>, body: Value) -> Value {
        self.call_as(FRIEND, kind, channel, body)
    }

    /// [`Owner::call`] over contact `friend` ([`Owner::send_as`]).
    pub(super) fn call_as(
        &mut self,
        friend: i64,
        kind: &str,
        channel: Option<&str>,
        body: Value,
    ) -> Value {
        let rid = json!(self.send_as(friend, kind, channel, &body));
        for _ in 0..POLLS {
            if let Some(i) = self.responses.iter().position(|r| r["request_id"] == rid) {
                let resp = self.responses.remove(i);
                assert_eq!(resp["ok"], true, "{kind}: {resp}");
                return resp["body"].clone();
            }
            self.pump(STEP);
        }
        panic!("no response to {kind}");
    }

    pub(super) fn event(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..POLLS {
            if let Some(e) = self.received.iter().find(|e| pred(e)) {
                return e.clone();
            }
            self.pump(STEP);
        }
        panic!(
            "event not received; got {:?}",
            self.received.iter().map(|e| &e["type"]).collect::<Vec<_>>()
        );
    }
}

/// A running engine in the pipeline (no bot runtime attached), an owner who created a
/// community on it, the community and its first channel.
pub(super) fn open_community(
    dir: &std::path::Path,
    config: EngineConfig,
    clock: Arc<dyn Clock>,
    setup: impl FnOnce(&mut Engine) + Send + 'static,
) -> (Pipeline, Owner, CommunityId, String) {
    let keys = zaun_community_engine::HostKeys::generate().unwrap();
    let host_pk = keys.host.public_key();
    let log = Logger::new(Level::Off);
    let db = dir.join("host.db");
    let engine_clock = Arc::clone(&clock);
    let mut pipeline = Pipeline::start_engine(
        move || {
            let mut engine = Engine::open(&db, keys, config, engine_clock)?;
            setup(&mut engine);
            Ok(engine)
        },
        Arc::clone(&clock),
        log,
    )
    .unwrap();
    let (calls_tx, calls) = unbounded();
    let port = Arc::new(FakePort {
        calls: calls_tx,
        connections: 0,
        friends: Vec::new(),
        refuse_files: None,
    });
    let (events_tx, events_rx) = bounded::<TransportEvent>(64);
    let files = Arc::new(Files::new(dir));
    pipeline
        .attach(port, events_rx.into_iter(), files, 10, log)
        .unwrap();
    events_tx
        .send(TransportEvent::Opened(FRIEND, true))
        .unwrap();
    let mut owner = Owner {
        events: events_tx,
        calls,
        reasm: Reassembler::new(),
        responses: Vec::new(),
        received: Vec::new(),
        community: None,
    };
    let welcome = owner.call(
        "session.hello",
        None,
        json!({"versions": {"min": 1, "max": 1},
        "client_nonce": Nonce::random().unwrap(), "capabilities": ["frag"], "community_id": null}),
    );
    let challenge = serde_json::from_value(welcome["host_challenge"].clone()).unwrap();
    let owner_key = SecretKey::generate().unwrap();
    let now = clock.now_ms();
    let host = HostInfo::new(host_pk, vec!["simplex:/contact#/?v=2&smp=test".to_owned()]);
    let g = genesis(
        &SecretKey::generate().unwrap(),
        &SecretKey::generate().unwrap().public_key(),
        &owner_key.public_key(),
        DescriptorContent::new("Bots"),
        &host,
        now,
    )
    .unwrap();
    let create = create_body(&g, &owner_key, challenge, "Owner", now).unwrap();
    owner.community = Some(g.community_id());
    let created = owner.call(
        "community.create",
        None,
        serde_json::to_value(&create).unwrap(),
    );
    let general = created["cursors"]["channels"][0]["channel_id"]
        .as_str()
        .unwrap()
        .to_owned();
    (pipeline, owner, g.community_id(), general)
}
