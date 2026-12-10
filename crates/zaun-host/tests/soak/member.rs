//! One soak client: an e2e [`Peer`] (a real `simplex_client::Client` and the protocol crate's
//! `Session`, the same sans-IO session zaun-client wraps) behind its own network forwarder, with
//! the commands it has in flight and what came back, as plain JSON.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;
use zaun_community_protocol::client::{ClientEvent, Session, SessionState};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::ids::{ChannelId, CommunityId, RequestId};

use super::net::Proxy;
use super::util::now_ms;
use crate::e2e::peer::Peer;

/// What a command was for, so its answer lands in the right place.
#[derive(Debug, Clone)]
pub enum Tag {
    None,
    /// A ledger post (index into the ledger).
    Post(usize),
    Edit(usize),
    Delete(usize),
    React(usize, String),
    Job(usize),
    History(String),
    Probe(u64),
}

/// A command waiting for its answer.
#[derive(Debug, Clone)]
pub struct Pending {
    pub kind: &'static str,
    pub at: u64,
    pub tag: Tag,
}

/// What a pump brought.
#[derive(Debug, Clone)]
pub enum Got {
    Answer {
        kind: &'static str,
        tag: Tag,
        sent: u64,
        at: u64,
        result: Result<Value, Value>,
    },
    Event(Ev),
    Welcome(u64),
    Rejected(String),
    Gap(String),
    /// The session cannot repair a stream by resuming (the app must reload it).
    Resync(String),
}

/// An event, as JSON.
#[derive(Debug, Clone)]
pub struct Ev {
    pub at: u64,
    pub kind: String,
    pub channel: Option<String>,
    /// `seq` is a channel_seq (else a member_seq, or none on the live stream).
    pub channel_seq: bool,
    pub seq: Option<u64>,
    pub actor: Option<String>,
    pub body: Value,
}

pub struct Member {
    pub idx: usize,
    pub name: &'static str,
    pub peer: Peer,
    pub proxy: Proxy,
    pub community: CommunityId,
    /// Own member id (base64url).
    pub member_id: String,
    /// The client is open (not asleep).
    pub online: bool,
    /// A long-lived client (counted in the delivery checks), not a passer-by.
    pub core: bool,
    pub pending: HashMap<RequestId, Pending>,
    /// When the session last stopped being ready, while it is not.
    pub unready_since: Option<u64>,
    /// Verified welcomes, by arrival.
    pub welcomes: Vec<u64>,
    /// Frames in and out (counted, then dropped).
    pub frames_in: u64,
    pub frames_out: u64,
}

/// Parses a command and sends it on `session`.
pub fn send_on(
    session: &mut Session,
    kind: &str,
    body: &Value,
    community: Option<CommunityId>,
    channel: Option<ChannelId>,
    now: u64,
) -> Result<Option<RequestId>, String> {
    let cmd = Command::parse(kind, &body.to_string()).map_err(|e| format!("{kind}: {e:?}"))?;
    session
        .send_command(&cmd, community, channel, now)
        .map_err(|e| format!("{kind}: {e:?}"))
}

impl Member {
    pub fn ready(&self) -> bool {
        self.online && self.peer.session.state() == &SessionState::Ready
    }

    pub fn state(&self) -> String {
        if !self.online {
            return "asleep".into();
        }
        format!("{:?}", self.peer.session.state())
    }

    /// Sends `kind` with `body` (channel-scoped when `channel` is given).
    pub fn send(
        &mut self,
        kind: &'static str,
        body: Value,
        channel: Option<&str>,
        tag: Tag,
    ) -> Result<RequestId, String> {
        if !self.ready() {
            return Err(format!("{}: not ready ({})", self.name, self.state()));
        }
        let ch = channel.map(|c| ChannelId::from_b64(c).unwrap());
        let now = self.peer.now();
        let id = send_on(
            &mut self.peer.session,
            kind,
            &body,
            Some(self.community),
            ch,
            now,
        )?
        .ok_or_else(|| format!("{kind}: no request id"))?;
        self.pending.insert(
            id,
            Pending {
                kind,
                at: now_ms(),
                tag,
            },
        );
        let (_, texts) = self.peer.flush();
        self.frames_out += texts.len() as u64;
        self.peer.raw_out.clear();
        Ok(id)
    }

    /// Sends a `signal.*` (no answer).
    pub fn signal(&mut self, kind: &str, body: Value, channel: Option<&str>) {
        if !self.ready() {
            return;
        }
        let ch = channel.map(|c| ChannelId::from_b64(c).unwrap());
        let now = self.peer.now();
        let _ = send_on(
            &mut self.peer.session,
            kind,
            &body,
            Some(self.community),
            ch,
            now,
        );
        self.peer.flush();
        self.peer.raw_out.clear();
    }

    /// Feeds what arrived to the session and returns what came of it.
    pub fn pump(&mut self) -> Vec<Got> {
        if !self.online {
            return Vec::new();
        }
        self.peer.pump();
        self.frames_in += self.peer.raw_in.len() as u64;
        self.frames_out += self.peer.raw_out.len() as u64;
        self.peer.raw_in.clear();
        self.peer.raw_out.clear();
        let mut out = Vec::new();
        for (at, e) in std::mem::take(&mut self.peer.inbox) {
            match e {
                ClientEvent::Response(r) => {
                    let Some(p) = self.pending.remove(&r.request_id) else {
                        continue;
                    };
                    let result = match &r.result {
                        Ok(raw) => Ok(serde_json::from_str(raw.get()).unwrap_or(Value::Null)),
                        Err(e) => Err(serde_json::to_value(e).unwrap_or(Value::Null)),
                    };
                    out.push(Got::Answer {
                        kind: p.kind,
                        tag: p.tag,
                        sent: p.at,
                        at: now_ms().min(at.max(p.at)),
                        result,
                    });
                }
                ClientEvent::Event(r) => {
                    let env = &r.envelope;
                    out.push(Got::Event(Ev {
                        at: now_ms(),
                        kind: env.kind.clone(),
                        // Only the channel stream's sequence is a channel_seq.
                        channel: env.channel_id.map(|c| c.to_b64()),
                        channel_seq: matches!(
                            env.stream,
                            zaun_community_protocol::envelope::Stream::Channel
                        ),
                        seq: env.sequence,
                        actor: env.actor_id.map(|a| a.to_b64()),
                        body: serde_json::from_str(env.body.get()).unwrap_or(Value::Null),
                    }));
                }
                ClientEvent::Welcome(_) => {
                    self.welcomes.push(now_ms());
                    out.push(Got::Welcome(now_ms()));
                }
                ClientEvent::WelcomeRejected(e) => out.push(Got::Rejected(format!("{e:?}"))),
                ClientEvent::Gap(g) => out.push(Got::Gap(format!("{g:?}"))),
                ClientEvent::ResyncRequired { stream, channel_id } => {
                    out.push(Got::Resync(format!(
                        "{stream:?} {}",
                        channel_id.map(|c| c.to_b64()).unwrap_or_default()
                    )))
                }
                _ => {}
            }
        }
        match (self.ready(), self.unready_since) {
            (true, Some(_)) => self.unready_since = None,
            (false, None) if self.online => self.unready_since = Some(now_ms()),
            _ => {}
        }
        out
    }

    /// Closes the client (store saved, session kept), as an app put to sleep.
    pub fn sleep(&mut self) {
        if !self.online {
            return;
        }
        self.pump();
        self.peer.go_offline();
        let now = self.peer.now();
        self.peer.session.set_transport(false, now);
        self.online = false;
        self.unready_since = None;
    }

    /// Opens the store again and says hello (the session resumes behind it).
    pub fn wake(&mut self) {
        if self.online {
            return;
        }
        self.peer.come_back();
        let now = self.peer.now();
        self.peer.session.set_transport(true, now);
        self.online = true;
        self.unready_since = Some(now_ms());
        let _ = self.peer.session.hello(now);
        self.peer.flush();
    }

    /// The client's store directory (for the desync chaos).
    pub fn store_dir(&self) -> PathBuf {
        self.peer.dir.clone()
    }
}
