//! The members an event names, for bots (zaun:bot 1.2's `event-members`): a bot's copy of a
//! `message.created` or `message.updated` carries its author, and of a `reaction.added` or
//! `reaction.removed` the member who reacted, as `body.members: [{member_id, bot_id?,
//! display_name, role_ids}]`. It is what every member sees beside a message, so it needs no
//! capability; it spares a bot a `member.get` per message to tell people from bots. Only bots
//! get it (hosted or external, as `before`); clients' copies are unchanged.

use rusqlite::Connection;
use serde_json::{Value, json};
use zaun_community_protocol::model::MembershipState as S;

use crate::prelude::*;
use crate::service::Actor;

/// The member event `env` (a parsed envelope) names, if it is one that names one.
pub(crate) fn subject(env: &Value) -> Option<MemberId> {
    let key = match env["type"].as_str()? {
        "message.created" | "message.updated" => "author_id",
        "reaction.added" | "reaction.removed" => "member_id",
        _ => return None,
    };
    MemberId::from_b64(env["body"][key].as_str()?).ok()
}

/// What a bot is told of `actor`: `None` for a member that has left, is banned or waits for
/// admission (the protocol shows none of them).
pub(crate) fn summary(actor: &Actor) -> Option<Value> {
    let m = &actor.member;
    if matches!(m.state, S::Left | S::Banned | S::Pending) {
        return None;
    }
    let mut out = json!({
        "member_id": m.member_id.to_b64(),
        "display_name": m.nickname.clone().unwrap_or_default(),
        "role_ids": actor.roles.iter().map(|r| r.id.to_b64()).collect::<Vec<_>>(),
    });
    if let Some(bot) = m.bot_id {
        out["bot_id"] = Value::String(bot.to_b64());
    }
    Some(out)
}

/// The summary of the member `env` names, read now (`sync.*` pages).
///
/// # Errors
/// SQLite errors.
pub(crate) fn load(
    conn: &Connection,
    c: CommunityId,
    env: &Value,
    now: u64,
) -> rusqlite::Result<Option<Value>> {
    let Some(m) = subject(env) else {
        return Ok(None);
    };
    Ok(Actor::load(conn, c, m, now)?.as_ref().and_then(summary))
}

/// `json` (an envelope) with `body.members` set to `[summary]`; unchanged when it is not a JSON
/// object.
pub(crate) fn with_member(json: &str, summary: &Value) -> String {
    let Ok(mut env) = serde_json::from_str::<Value>(json) else {
        return json.to_owned();
    };
    match env.get_mut("body").and_then(Value::as_object_mut) {
        Some(body) => {
            body.insert("members".into(), Value::Array(vec![summary.clone()]));
            serde_json::to_string(&env).unwrap_or_else(|_| json.to_owned())
        }
        None => json.to_owned(),
    }
}
