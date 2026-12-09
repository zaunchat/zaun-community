//! [`EngineBotControl`]: the operator's requests as jobs on the engine's admin queue.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_engine::bot_policy::BotPolicy;
use zaun_community_protocol::ids::{BotId, CommunityId};
use zaun_community_protocol::signed::{SUPPORTED_WORLDS, host_runs, parse_package, verify_package};

use crate::registry::RegistryClient;
use crate::runtime::AdminJob;

/// How long the operator waits for the engine.
pub(super) const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// The control socket's handler while bots are on.
#[derive(Debug)]
pub struct EngineBotControl {
    /// The engine's admin queue.
    pub admin: Sender<AdminJob>,
    /// `[bots] allow_unsigned`, for `inspect`.
    pub allow_unsigned: bool,
    /// Bots' recent log lines.
    pub logs: Option<Arc<crate::bots::BotLogs>>,
    /// The registries, for `search`, installs by app id and updates.
    pub registry: Option<Arc<RegistryClient>>,
    /// The engine's bot policy, for what an update asks beyond a bot's grants.
    pub policy: BotPolicy,
    /// The last package downloaded, so `install` after `inspect` downloads it once.
    pub(super) last: Mutex<Option<(String, Vec<u8>)>>,
}

pub(super) fn refuse(msg: impl std::fmt::Display) -> Value {
    json!({ "error": msg.to_string() })
}

/// The engine's refusal with its details (`field`, `reason`, ...), so the operator sees what
/// was wrong, not only "malformed request".
pub(super) fn engine_refusal(e: &zaun_community_protocol::envelope::ErrorBody) -> String {
    let mut text = format!("{:?}: {}", e.code, e.message);
    if let Ok(Value::Object(extras)) = serde_json::to_value(&e.extras) {
        let details: Vec<String> = extras
            .iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| match v {
                Value::String(s) => format!("{k} {s}"),
                other => format!("{k} {other}"),
            })
            .collect();
        if !details.is_empty() {
            text = format!("{text} ({})", details.join(", "));
        }
    }
    text
}

impl EngineBotControl {
    /// A handler on the engine's admin queue.
    #[must_use]
    pub fn new(
        admin: Sender<AdminJob>,
        allow_unsigned: bool,
        logs: Option<Arc<crate::bots::BotLogs>>,
        registry: Option<Arc<RegistryClient>>,
        policy: BotPolicy,
    ) -> Self {
        Self {
            admin,
            allow_unsigned,
            logs,
            registry,
            policy,
            last: Mutex::new(None),
        }
    }

    /// Checks package bytes here first, so a broken one is refused with the exact reason (the
    /// engine answers only `BAD_REQUEST package`).
    pub(super) fn package(&self, bytes: Vec<u8>) -> Result<Vec<u8>, Value> {
        let verified = parse_package(&bytes)
            .and_then(|p| verify_package(p, self.allow_unsigned))
            .map_err(|e| refuse(format!("not a valid package: {e}")))?;
        let world = &verified.header.world;
        if !host_runs(world) {
            return Err(refuse(format!(
                "the package is built for {world}; this host runs {}: it needs a newer zaun-host",
                SUPPORTED_WORLDS.join(", ")
            )));
        }
        Ok(bytes)
    }

    /// The community, and the bot named by its base64url id or its `app_id`.
    pub(super) fn ids(
        &self,
        community: &str,
        bot: Option<&str>,
    ) -> Result<(CommunityId, Option<BotId>), Value> {
        let c = CommunityId::from_b64(community).map_err(|_| refuse("not a community id"))?;
        let Some(name) = bot else {
            return Ok((c, None));
        };
        if let Ok(b) = BotId::from_b64(name) {
            return Ok((c, Some(b)));
        }
        let list = self.run(c, OperatorBotOp::List);
        if list.get("error").is_some() {
            return Err(list);
        }
        let cards = list
            .get("bots")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        cards
            .iter()
            .find(|card| card.get("app_id").and_then(Value::as_str) == Some(name))
            .and_then(|card| card.get("bot_id").and_then(Value::as_str))
            .and_then(|id| BotId::from_b64(id).ok())
            .map(|b| (c, Some(b)))
            .ok_or_else(|| refuse(format!("no bot {name:?} (give its id or app_id)")))
    }

    pub(super) fn run(&self, community: CommunityId, op: OperatorBotOp) -> Value {
        let (reply, answer) = bounded(1);
        if self
            .admin
            .send(AdminJob::Operator {
                community,
                op: Box::new(op),
                reply,
            })
            .is_err()
        {
            return refuse("the host is stopping");
        }
        match answer.recv_timeout(ANSWER_WAIT) {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => refuse(engine_refusal(&e)),
            Err(_) => refuse("no answer from the engine"),
        }
    }

    pub(super) fn inspect(&self, source: &str, find: &crate::control::Find) -> Value {
        let got = match self.obtain(source, find) {
            Ok(g) => g,
            Err(e) => return e,
        };
        let bytes = got.bytes;
        let sha3 = zaun_community_protocol::crypto::content_hash(&bytes);
        let verified = parse_package(&bytes).and_then(|p| verify_package(p, self.allow_unsigned));
        match verified {
            Ok(v) => super::obtain::with_extra(
                json!({
                    "manifest": serde_json::from_slice::<Value>(&v.manifest).unwrap_or(Value::Null),
                    "publisher": v.publisher.map(|p| p.to_b64()),
                    "signed": v.signed(),
                    "sha3": zaun_community_protocol::b64::encode(&sha3),
                }),
                got.extra,
            ),
            Err(e) => refuse(format!("not a valid package: {e}")),
        }
    }
}
