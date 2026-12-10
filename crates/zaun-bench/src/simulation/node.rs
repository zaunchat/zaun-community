//! One simulated member: a protocol [`Session`] while online, a few cursors while offline.
//!
//! Offline members keep only what a real client persists (binding and cursors), so the
//! simulation's own memory stays small next to the engine's.

use zaun_community_engine::transport::TransportRef;
use zaun_community_protocol::client::{ClientEvent, ProtocolError, Response, Session};
use zaun_community_protocol::command::object::Binding;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::ChannelId;

/// A member (or the owner) of the benchmark community.
#[derive(Debug)]
pub struct Node {
    /// The transport name of its connection.
    pub tref: TransportRef,
    /// The live session while online.
    pub session: Option<Session>,
    /// The binding learnt at admission.
    pub binding: Option<Binding>,
    /// Persisted member-stream cursor.
    pub member_seq: u64,
    /// Persisted cursor of the text channel.
    pub channel_seq: u64,
    /// Final responses not yet taken.
    pub responses: Vec<Response>,
    /// Send `sync.resume` as soon as the welcome verifies (a reconnect).
    pub resume_on_welcome: bool,
    /// `message.created` events applied.
    pub messages: u64,
    /// `channel.activity` digests received.
    pub digests: u64,
    /// Gaps detected and resyncs required.
    pub gaps: u64,
    /// Give-ups, protocol errors and error responses.
    pub anomalies: u64,
    /// Transient refusals (`RATE_LIMITED`, `BUSY`, …) the session will retry.
    pub retries: u64,
    /// When the latest refused request may be retried.
    pub retry_at: Option<u64>,
    /// Queued in the simulation's to-flush list.
    pub dirty: bool,
    /// Transport messages the host sent this node, and their bytes (cold-start accounting).
    pub got: (u64, u64),
    /// Transport messages this node sent the host, and their bytes.
    pub sent: (u64, u64),
    /// Keeps `message.send` responses (the `messages` scenario reads their ids); others are
    /// dropped, as a long fan-out would pile them up.
    pub keep_sends: bool,
}

impl Node {
    /// An offline node named `tref`.
    #[must_use]
    pub fn new(tref: String) -> Self {
        Self {
            tref: TransportRef(tref),
            session: None,
            binding: None,
            member_seq: 0,
            channel_seq: 0,
            responses: Vec::new(),
            resume_on_welcome: false,
            messages: 0,
            digests: 0,
            gaps: 0,
            anomalies: 0,
            retries: 0,
            retry_at: None,
            dirty: false,
            got: (0, 0),
            sent: (0, 0),
            keep_sends: false,
        }
    }

    /// Applies what the session reported.
    pub fn observe(&mut self, events: Vec<ClientEvent>, now: u64) {
        for e in events {
            match e {
                ClientEvent::Welcome(_) if self.resume_on_welcome => {
                    self.resume_on_welcome = false;
                    let resumed = self.session.as_mut().map(|s| s.resume_request(now));
                    if !matches!(resumed, Some(Ok(_))) {
                        self.anomalies += 1;
                    }
                }
                ClientEvent::Welcome(_) => {}
                ClientEvent::Response(r) => {
                    if r.result.is_err() {
                        self.anomalies += 1;
                    }
                    if r.kind != "sync.resume" && (r.kind != "message.send" || self.keep_sends) {
                        self.responses.push(r);
                    }
                }
                ClientEvent::Event(r) => match r.event {
                    Event::MessageCreated(_) => self.messages += 1,
                    Event::ChannelActivity(_) => self.digests += 1,
                    _ => {}
                },
                ClientEvent::Gap(_) | ClientEvent::ResyncRequired { .. } => self.gaps += 1,
                ClientEvent::Retrying { retry_at_ms, .. } => {
                    self.retries += 1;
                    self.retry_at = Some(retry_at_ms);
                }
                // What the host sent while the node was away (a stalled member's resume
                // hint) arrives before the welcome; the hello's own resume reads it again.
                ClientEvent::ProtocolError(ProtocolError::NotReady) => {}
                ClientEvent::WelcomeRejected(_)
                | ClientEvent::GaveUp { .. }
                | ClientEvent::ProtocolError(_) => self.anomalies += 1,
            }
        }
    }

    /// Saves the cursors and drops the session.
    pub fn go_offline(&mut self, channel: Option<ChannelId>) {
        if let Some(s) = self.session.take() {
            self.member_seq = s.cursors().member();
            if let Some(seq) = channel.and_then(|c| s.cursors().channel(&c)) {
                self.channel_seq = seq;
            }
            if self.binding.is_none() {
                self.binding = s.binding();
            }
        }
    }
}
