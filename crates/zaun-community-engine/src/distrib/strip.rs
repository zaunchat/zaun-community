//! The message-content capability (specification §8.13): a bot without `message_content` gets
//! message events without content, embeds and attachments, except for messages that mention
//! it, reply to it or that it wrote, and AutoMod alerts without what matched.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, MessageId};

use crate::repo::bots;

/// Whether member `m` is a bot that lacks `message_content`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn needs_stripping(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<bool> {
    Ok(bots::of_member(conn, c, m)?.is_some_and(|row| !row.grants.capabilities.message_content))
}

fn author(conn: &Connection, c: CommunityId, id: &Value) -> rusqlite::Result<Option<MemberId>> {
    match id.as_str().and_then(|s| MessageId::from_b64(s).ok()) {
        Some(id) => message_author(conn, c, id),
        None => Ok(None),
    }
}

/// Whether bot `bot` wrote message `id` or is among its stored member mentions: an edit of
/// such a message reaches it whole.
fn wrote_or_mentioned(
    conn: &Connection,
    c: CommunityId,
    id: &Value,
    bot: MemberId,
) -> rusqlite::Result<bool> {
    let Some(id) = id.as_str().and_then(|s| MessageId::from_b64(s).ok()) else {
        return Ok(false);
    };
    Ok(crate::repo::messages::get(conn, c, id)?
        .is_some_and(|m| m.author == bot || m.mentions.members.contains(&bot)))
}

/// The author of message `id`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn message_author(
    conn: &Connection,
    c: CommunityId,
    id: MessageId,
) -> rusqlite::Result<Option<MemberId>> {
    conn.prepare_cached(
        "SELECT author_member_id FROM messages WHERE community_id = ?1 AND message_id = ?2",
    )?
    .query_row(params![c.as_bytes(), id.as_bytes()], |r| {
        r.get::<_, Vec<u8>>(0)
    })
    .optional()
    .map(|b| b.and_then(|b| MemberId::from_slice(&b)))
}

/// Whether the envelope's channel is a DM: a DM to a bot is always whole (§8.15).
fn in_dm(conn: &Connection, c: CommunityId, ch: &Value) -> rusqlite::Result<bool> {
    match ch.as_str().and_then(|s| ChannelId::from_b64(s).ok()) {
        Some(ch) => Ok(crate::repo::dms::get(conn, c, ch)?.is_some()),
        None => Ok(false),
    }
}

/// `json` (an event envelope) as bot `bot` may see it.
///
/// # Errors
/// SQLite errors; a payload that is not JSON is returned unchanged.
pub(crate) fn for_bot(
    conn: &Connection,
    c: CommunityId,
    bot: MemberId,
    json: &str,
) -> rusqlite::Result<String> {
    for_bot_with(conn, c, bot, json, None)
}

/// `json` (a `message.updated` envelope) with `before`, the text before the edit (§8.13):
/// for bots only (hosted or external), which read the message whole. A payload that is not a JSON object
/// is returned unchanged.
pub(crate) fn with_before(json: &str, before: &str) -> String {
    let Ok(mut env) = serde_json::from_str::<Value>(json) else {
        return json.to_owned();
    };
    match env.get_mut("body").and_then(Value::as_object_mut) {
        Some(body) => {
            body.insert("before".into(), Value::String(before.to_owned()));
            serde_json::to_string(&env).unwrap_or_else(|_| json.to_owned())
        }
        None => json.to_owned(),
    }
}

/// [`for_bot`], with `before` added when the bot may read the message whole.
///
/// # Errors
/// SQLite errors; a payload that is not JSON is returned unchanged.
pub(crate) fn for_bot_with(
    conn: &Connection,
    c: CommunityId,
    bot: MemberId,
    json: &str,
    before: Option<&str>,
) -> rusqlite::Result<String> {
    let Ok(mut env) = serde_json::from_str::<Value>(json) else {
        return Ok(json.to_owned());
    };
    let kind = env["type"].as_str().unwrap_or_default().to_owned();
    // What matched is a piece of a member's message (or name): content the bot may not read.
    if kind == "automod.alert" {
        if let Some(body) = env.get_mut("body").and_then(Value::as_object_mut) {
            body.insert("matched".into(), Value::String(String::new()));
        }
        return Ok(serde_json::to_string(&env).unwrap_or_else(|_| json.to_owned()));
    }
    if kind != "message.created" && kind != "message.updated" {
        return Ok(json.to_owned());
    }
    let me = Value::String(bot.to_b64());
    let body = &env["body"];
    let keep = body["author_id"] == me
        || body["mentions"]["members"]
            .as_array()
            .is_some_and(|l| l.contains(&me))
        || author(conn, c, &body["reply_to"])? == Some(bot)
        || (kind == "message.updated" && wrote_or_mentioned(conn, c, &body["message_id"], bot)?)
        || in_dm(conn, c, &env["channel_id"])?;
    if keep {
        return Ok(before.map_or_else(|| json.to_owned(), |b| with_before(json, b)));
    }
    if let Some(body) = env.get_mut("body").and_then(Value::as_object_mut) {
        body.insert("content".into(), Value::String(String::new()));
        body.remove("embeds");
        if kind == "message.created" {
            body.insert("attachments".into(), Value::Array(Vec::new()));
        }
    }
    Ok(serde_json::to_string(&env).unwrap_or_else(|_| json.to_owned()))
}

/// Whether stored message `m` concerns bot `bot` as [`for_bot`] decides for its events: the
/// bot wrote it, is among its stored member mentions, or it replies to the bot's message. (A
/// DM's messages always concern the bot; the caller checks the channel.)
///
/// # Errors
/// SQLite errors.
pub(crate) fn concerns(
    conn: &Connection,
    c: CommunityId,
    bot: MemberId,
    m: &crate::repo::messages::MessageRecord,
) -> rusqlite::Result<bool> {
    if m.author == bot || m.mentions.members.contains(&bot) {
        return Ok(true);
    }
    Ok(match m.reply_to {
        Some(r) => message_author(conn, c, r)? == Some(bot),
        None => false,
    })
}

/// [`for_bot`] over a list of message objects (`message.history` for a bot actor).
pub(crate) fn strip_message(
    m: &mut zaun_community_protocol::command::object::Message,
    bot: MemberId,
    reply_author: Option<MemberId>,
) {
    let keep = m.author_id == bot || m.mentions.members.contains(&bot) || reply_author == Some(bot);
    if !keep {
        m.content.clear();
        m.embeds.clear();
        m.attachments.clear();
    }
}
