//! The fake host of the `client_*` tests: parses what the session sends with the host-side
//! parsers and answers with framed envelopes. Re-exports `client_fixture.rs`.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use crate::client_fixture as base;

pub use base::*;
use serde::Serialize;
use serde_json::Map;
use zaun_community_protocol::client::owner::Genesis;
use zaun_community_protocol::client::{ClientEvent, Session};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::Binding;
use zaun_community_protocol::command::session::{Hello, HostAttachments, Welcome};
use zaun_community_protocol::crypto::{self, SecretKey};
use zaun_community_protocol::envelope::{
    CommandEnvelope, ErrorBody, ResponseEnvelope, parse_command,
};
use zaun_community_protocol::framing::{Inbound, Pushed, Reassembler, classify};
use zaun_community_protocol::ids::{Challenge, CommunityId, Incarnation, Nonce, RequestId};
use zaun_community_protocol::signed::{HostSessionProof, SignedObject};

#[derive(Debug)]
pub struct FakeHost {
    pub key: SecretKey,
    pub challenge: Challenge,
    pub budget: usize,
    /// Signs the session proof instead of `key` (an impostor without the host key).
    pub proof_key: Option<SecretKey>,
    /// `session.welcome.attachments`.
    pub attachments: Option<HostAttachments>,
    /// `session.welcome.incarnation`.
    pub incarnation: Incarnation,
    /// `session.welcome.capabilities`.
    pub capabilities: Vec<String>,
    reassembler: Reassembler,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeHost {
    pub fn new() -> Self {
        Self {
            key: key(HOST),
            challenge: Challenge::from_bytes([0xc3; 32]),
            budget: BUDGET,
            proof_key: None,
            attachments: None,
            incarnation: Incarnation::from_bytes([0x1c; 16]),
            capabilities: vec!["frag".into()],
            reassembler: Reassembler::new(),
        }
    }

    /// Reassembles one message; `Some(json)` when a frame completes.
    pub fn reassemble(&mut self, text: &str) -> Option<String> {
        match classify(text) {
            Inbound::Whole(json) => Some(json.to_owned()),
            Inbound::Fragment(f) => match self.reassembler.push(f, NOW) {
                Pushed::Complete(json) => Some(json),
                _ => None,
            },
            other => panic!("unexpected client text {other:?}"),
        }
    }

    /// Drains the session's transport and parses every command with the host parsers.
    pub fn take(&mut self, session: &mut Session) -> Vec<CommandEnvelope> {
        session
            .drain_transmit()
            .iter()
            .filter_map(|t| self.reassemble(t))
            .map(|json| parse_command(&json, None).unwrap())
            .collect()
    }

    /// A welcome for `hello`, proving `pair` when given; `nonce` overrides the echoed nonce.
    pub fn welcome(
        &self,
        hello: &CommandEnvelope,
        pair: Option<&Genesis>,
        binding: Option<Binding>,
        nonce: Option<Nonce>,
    ) -> Vec<String> {
        let welcome = self.welcome_body(hello, pair, binding, nonce);
        self.ok(hello.request_id.unwrap(), &welcome)
    }

    /// A welcome proving `pair` without carrying it, as for a hello that named it (§6.2).
    pub fn welcome_leaving_out(
        &self,
        hello: &CommandEnvelope,
        pair: &Genesis,
        binding: Option<Binding>,
    ) -> Vec<String> {
        let mut welcome = self.welcome_body(hello, Some(pair), binding, None);
        welcome.descriptor = None;
        welcome.delegation = None;
        self.ok(hello.request_id.unwrap(), &welcome)
    }

    fn welcome_body(
        &self,
        hello: &CommandEnvelope,
        pair: Option<&Genesis>,
        binding: Option<Binding>,
        nonce: Option<Nonce>,
    ) -> Welcome {
        let body = hello_body(hello);
        let host_public_key = self.key.public_key();
        let host_id = crypto::host_id(&host_public_key);
        let proof = HostSessionProof {
            host_id,
            client_nonce: nonce.unwrap_or(body.client_nonce),
            host_challenge: self.challenge,
            community_id: pair.map(Genesis::community_id),
            delegation_epoch: pair.map(|g| g.delegation.object().epoch),
            issued_at: NOW,
        };
        Welcome {
            version: 1,
            host_public_key,
            host_id,
            host_challenge: self.challenge,
            incarnation: self.incarnation,
            proof: proof
                .sign(self.proof_key.as_ref().unwrap_or(&self.key))
                .unwrap()
                .to_json(),
            capabilities: self.capabilities.clone(),
            limits: Map::new(),
            binding,
            descriptor: pair.map(|g| g.descriptor.to_json()),
            delegation: pair.map(|g| g.delegation.to_json()),
            attachments: self.attachments.clone(),
            voice: None,
            expressions: None,
        }
    }

    pub fn ok(&self, id: RequestId, body: &impl Serialize) -> Vec<String> {
        let response = ResponseEnvelope::ok_json(id, body).unwrap();
        frame(&serde_json::to_string(&response).unwrap(), self.budget)
    }

    pub fn err(&self, id: RequestId, error: ErrorBody) -> Vec<String> {
        let response = ResponseEnvelope::error(Some(id), error);
        frame(&serde_json::to_string(&response).unwrap(), self.budget)
    }
}

pub fn hello_body(env: &CommandEnvelope) -> Hello {
    match Command::parse(&env.kind, env.body.get()).unwrap() {
        Command::SessionHello(h) => h,
        other => panic!("not a hello: {other:?}"),
    }
}

/// A session whose welcome verified for the genesis community, bound as `member_id()`.
pub fn bound_session(host: &mut FakeHost, genesis: &Genesis) -> Session {
    bound_with(host, genesis, session(Some(genesis.community_id())))
}

/// [`bound_session`] without the keep-alive (§10.5): for tests that let hours pass.
pub fn bound_quiet_session(host: &mut FakeHost, genesis: &Genesis) -> Session {
    let mut config = config(Some(genesis.community_id()));
    config.keep_alive = false;
    bound_with(host, genesis, Session::new(config))
}

/// Says hello on `s` and verifies the welcome for the genesis community.
pub fn bound_with(host: &mut FakeHost, genesis: &Genesis, mut s: Session) -> Session {
    s.hello(NOW).unwrap();
    let hello = host.take(&mut s).remove(0);
    let binding = Binding {
        community_id: genesis.community_id(),
        member_id: member_id(),
    };
    let events = feed(
        &mut s,
        host.welcome(&hello, Some(genesis), Some(binding), None),
        NOW,
    );
    assert!(
        matches!(events[..], [ClientEvent::Welcome(_)]),
        "{events:?}"
    );
    s
}

/// A fake host and a bound, verified session for the genesis community.
pub fn bound_setup() -> (FakeHost, Session, CommunityId) {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let s = bound_session(&mut host, &g);
    (host, s, g.community_id())
}
