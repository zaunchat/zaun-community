//! [`EngineBotControl`]: the operator's requests as jobs on the engine's admin queue.

use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::ids::{BotId, CommunityId};
use zaun_community_protocol::signed::{SUPPORTED_WORLDS, parse_package, verify_package};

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
    pub logs: Option<std::sync::Arc<crate::bots::BotLogs>>,
}

pub(super) fn refuse(msg: impl std::fmt::Display) -> Value {
    json!({ "error": msg.to_string() })
}

/// A package from the host's file system. URLs are fetched by the operator, not the host.
pub(super) fn read_source(source: &str) -> Result<Vec<u8>, Value> {
    if source.starts_with("https://") || source.starts_with("http://") {
        return Err(refuse("download the package first and give its path"));
    }
    std::fs::read(source).map_err(|e| refuse(format!("{source}: {e}")))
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
    /// Reads a package and checks it here first, so a broken one is refused with the exact
    /// reason (the engine answers only `BAD_REQUEST package`).
    pub(super) fn package(&self, source: &str) -> Result<Vec<u8>, Value> {
        let bytes = read_source(source)?;
        let verified = parse_package(&bytes)
            .and_then(|p| verify_package(p, self.allow_unsigned))
            .map_err(|e| refuse(format!("not a valid package: {e}")))?;
        let world = &verified.header.world;
        if !SUPPORTED_WORLDS.contains(&world.as_str()) {
            return Err(refuse(format!(
                "the package is built for {world}; this host runs {}",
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
                op,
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

    pub(super) fn inspect(&self, source: &str) -> Value {
        let bytes = match read_source(source) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let sha3 = zaun_community_protocol::crypto::content_hash(&bytes);
        let verified = parse_package(&bytes).and_then(|p| verify_package(p, self.allow_unsigned));
        match verified {
            Ok(v) => json!({
                "manifest": serde_json::from_slice::<Value>(&v.manifest).unwrap_or(Value::Null),
                "publisher": v.publisher.map(|p| p.to_b64()),
                "signed": v.signed(),
                "sha3": zaun_community_protocol::b64::encode(&sha3),
            }),
            Err(e) => refuse(format!("not a valid package: {e}")),
        }
    }
}
