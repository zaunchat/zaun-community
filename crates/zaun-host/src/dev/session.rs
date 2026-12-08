//! [`Session`]: a running dev host — the engine and the bot runtime over the in-process port,
//! its two members, and the JSON lines it writes.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, select};
use serde_json::{Value, json};
use zaun_community_engine::clock::Clock;
use zaun_community_protocol::ids::{BotId, CommunityId};

use super::data::DataDir;
use super::member::{DevMember, Received};
use super::package::DevBot;
use super::port::{DevPort, PortOut};
use crate::bots::{BotLogs, Bots};
use crate::prelude::*;
use crate::runtime::{AdminJob, Pipeline};

/// How long one request may wait for its response.
pub(super) const WAIT: Duration = Duration::from_secs(30);
/// How often the session looks at the bot's log while idle.
const TICK: Duration = Duration::from_millis(100);

/// The bot under development, as installed.
#[derive(Debug)]
pub(super) struct Installed {
    pub(super) bot_id: BotId,
    pub(super) bot: DevBot,
    pub(super) version: String,
}

/// A running dev host.
#[allow(missing_debug_implementations)]
pub struct Session<'a> {
    pub(super) pipeline: Option<Pipeline>,
    pub(super) bots: Option<Bots>,
    pub(super) logs: Option<Arc<BotLogs>>,
    pub(super) log_cursor: Option<u64>,
    pub(super) admin: Sender<AdminJob>,
    pub(super) frames: Receiver<PortOut>,
    pub(super) port: Arc<DevPort>,
    pub(super) members: Vec<DevMember>,
    pub(super) community: Option<CommunityId>,
    /// Channel name → id.
    pub(super) channels: BTreeMap<String, String>,
    /// Member id → display name.
    pub(super) names: HashMap<String, String>,
    /// Message id → its channel id, for clicks.
    pub(super) message_channels: HashMap<String, String>,
    /// Interaction id → the channel it was made in.
    pub(super) interaction_channels: HashMap<String, String>,
    pub(super) installed: Option<Installed>,
    /// `command.updated` events of the installed bot so far (one per start, as it registers).
    pub(super) registrations: u64,
    /// [`Session::registrations`] when the bot was last loaded.
    pub(super) load_mark: u64,
    /// Loads so far (the `N` of each `-dev.N` version).
    pub(super) loads: u64,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) out: &'a mut dyn Write,
    pub(super) dir: DataDir,
}

impl Session<'_> {
    /// Writes one JSON line.
    pub(super) fn emit(&mut self, v: &Value) {
        let _ = writeln!(self.out, "{v}");
        let _ = self.out.flush();
    }

    /// Serves `input` lines until it ends or asks to quit.
    ///
    /// # Errors
    /// [`HostError::EngineStopped`] when the engine stops under the session.
    pub fn serve(&mut self, input: &Receiver<String>) -> Result<(), HostError> {
        let frames = self.frames.clone();
        loop {
            select! {
                recv(input) -> line => match line {
                    Ok(l) => {
                        if !self.request(&l) {
                            return Ok(());
                        }
                    }
                    Err(_) => return Ok(()),
                },
                recv(frames) -> out => match out {
                    Ok(o) => self.port_out(o),
                    Err(_) => return Err(HostError::EngineStopped),
                },
                default(TICK) => {}
            }
            self.poll_logs();
            for m in &mut self.members {
                m.ack(self.community);
            }
        }
    }

    /// Runs request `kind` as member `who`: the response body, or the error body.
    pub(super) fn call(
        &mut self,
        who: usize,
        kind: &str,
        channel: Option<&str>,
        body: &Value,
    ) -> Result<Value, Value> {
        let failed = |m: String| json!({"code": "DEV", "message": m});
        let community = self.community;
        let Some(member) = self.members.get(who) else {
            return Err(failed(format!("no member {who}")));
        };
        let rid = json!(
            member
                .send(kind, community, channel, body)
                .map_err(|e| failed(e.to_string()))?
        );
        let frames = self.frames.clone();
        let mut waited = Duration::ZERO;
        loop {
            if let Some(r) = self.members[who].take_response(&rid) {
                return if r["ok"] == true {
                    Ok(r["body"].clone())
                } else {
                    Err(r["error"].clone())
                };
            }
            match frames.recv_timeout(TICK) {
                Ok(o) => self.port_out(o),
                Err(RecvTimeoutError::Timeout) => {
                    waited += TICK;
                    if waited >= WAIT {
                        return Err(failed(format!("no response to {kind}")));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(failed("the engine stopped".into()));
                }
            }
        }
    }

    /// Writes what the engine sent a member.
    pub(super) fn port_out(&mut self, out: PortOut) {
        match out {
            PortOut::Frame(friend, text) => {
                let Some(who) = self.members.iter().position(|m| m.friend == friend) else {
                    return;
                };
                if let Received::Events(events) = self.members[who].receive(&text) {
                    for e in events {
                        self.track(&e);
                        let line = self.describe(who, e);
                        self.emit(&json!({ "event": line }));
                    }
                }
            }
            PortOut::File(friend, caption, path) => {
                let to = self.members.iter().find(|m| m.friend == friend);
                let to = to.map(|m| m.name.clone());
                self.emit(&json!({"file": {"to": to, "caption": caption, "path": path}}));
            }
        }
    }

    /// Writes what members receive until `done` holds or `limit` passed; whether it held.
    pub(super) fn pump_until(&mut self, done: impl Fn(&Self) -> bool, limit: Duration) -> bool {
        let frames = self.frames.clone();
        let mut waited = Duration::ZERO;
        while !done(self) {
            if waited >= limit {
                return false;
            }
            match frames.recv_timeout(TICK) {
                Ok(o) => self.port_out(o),
                Err(RecvTimeoutError::Timeout) => waited += TICK,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        true
    }

    /// Writes the bot's new log lines; a trap or a crash stop as `crash`.
    pub(super) fn poll_logs(&mut self) {
        let (Some(logs), Some(bot)) = (&self.logs, &self.installed) else {
            return;
        };
        let id = bot.bot_id.to_b64();
        let (lines, next) = logs.after(&id, self.log_cursor);
        self.log_cursor = Some(next);
        for line in lines {
            let mut parts = line.splitn(3, ' ');
            let (at, level, text) = (parts.next(), parts.next(), parts.next());
            let (at, level) = (at.unwrap_or_default(), level.unwrap_or_default());
            let text = text.unwrap_or_default();
            let v = if level == "trap" || level == "disabled" {
                json!({"crash": {"bot": id, "kind": level, "error": text, "at": at}})
            } else {
                json!({"log": {"bot": id, "level": level, "line": text, "at": at}})
            };
            self.emit(&v);
        }
    }

    /// Stops the bots, the transport and the engine.
    pub fn stop(mut self) {
        drop(self.bots.take());
        self.members.clear();
        self.port.close();
        if let Some(mut p) = self.pipeline.take() {
            p.join_reader();
            p.stop_engine();
        }
        let _ = &self.dir;
    }
}
