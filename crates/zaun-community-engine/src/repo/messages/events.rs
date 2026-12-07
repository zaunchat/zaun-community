//! Keeping deleted and edited text out of the stored events (migration 0015).
//!
//! A message's `message.created` and `message.updated` events stay in `events` for the
//! channel stream's retention and are replayed by `sync.events`, `sync.resume` and exports.
//! Whenever a message is deleted or edited, its stored events are rewritten to its current
//! state, so the old text is not kept anywhere:
//! - a deleted (or removed) message's events become `message.deleted` `{message_id}` at the
//!   same sequence, keeping the envelope's other fields;
//! - an edited message's events carry the edited content, and their embeds, components,
//!   mentions and flags (where the event has them) become the current ones.
//!
//! Replaying the rewritten stream ends in the same state as the live one did: the message is
//! gone, or shows its last version.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use zaun_community_protocol::ids::{CommunityId, MessageId};

use crate::repo::events::streams::text;
use crate::repo::messages::MessageRecord;
use crate::repo::{messages, sql};

/// The `host_meta` key asking for [`backfill`] (written by migration 0015).
const BACKFILL_KEY: &str = "backfill.message_events";

/// The event types that carry a message's text, or (`attachment.updated`, when a relay-only
/// attachment was kept) its files' names.
const WITH_TEXT: &str = "type IN ('message.created', 'message.updated', 'attachment.updated')";

/// The message a stored channel event is about: `message_id` of `message.created`,
/// `message.updated` and `message.deleted`, `None` for any other type.
#[must_use]
pub fn subject_of(kind: &str, payload: &str) -> Option<MessageId> {
    if !matches!(
        kind,
        "message.created" | "message.updated" | "message.deleted"
    ) {
        return None;
    }
    let env: Value = serde_json::from_str(payload).ok()?;
    MessageId::from_b64(env["body"]["message_id"].as_str()?).ok()
}

/// Rewrites the stored text-carrying events of message `m` to its current state (see the
/// [module](self) documentation). Returns the events rewritten.
///
/// # Errors
/// SQLite errors, or a stored message row that does not decode.
pub fn redact(conn: &Connection, c: CommunityId, m: MessageId) -> rusqlite::Result<usize> {
    let current = messages::get(conn, c, m)?.filter(|r| r.content.is_some());
    let rows: Vec<(i64, String, String)> = conn
        .prepare_cached(&format!(
            "SELECT event_id, type, payload FROM events \
             WHERE community_id = ?1 AND subject_id = ?2 AND {WITH_TEXT}"
        ))?
        .query_map(params![c.as_bytes(), m.as_bytes()], |row| {
            Ok((row.get(0)?, row.get(1)?, text(row.get(2)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for (id, kind, payload) in rows {
        // A kept file stays as it was announced while its message lives.
        if kind == "attachment.updated" && current.is_some() {
            continue;
        }
        let (kind_now, rewritten) = match &current {
            Some(rec) => (kind.clone(), edited(&kind, &payload, rec)),
            None => ("message.deleted".to_owned(), deleted(&payload, m)),
        };
        if kind_now != kind || rewritten != payload {
            conn.prepare_cached("UPDATE events SET type = ?2, payload = ?3 WHERE event_id = ?1")?
                .execute(params![id, kind_now, rewritten.as_bytes()])?;
            n += 1;
        }
    }
    Ok(n)
}

/// `payload` as a `message.deleted` event of `m`: the envelope without its body, which
/// becomes `{message_id}`. A payload that is not a JSON object is replaced whole.
fn deleted(payload: &str, m: MessageId) -> String {
    let mut env = serde_json::from_str::<Map<String, Value>>(payload).unwrap_or_default();
    env.insert("type".into(), Value::from("message.deleted"));
    env.insert("body".into(), json!({ "message_id": m.to_b64() }));
    serde_json::to_string(&env).unwrap_or_default()
}

/// `payload` (a `message.created` or `message.updated`) carrying `rec`'s current state.
fn edited(kind: &str, payload: &str, rec: &MessageRecord) -> String {
    let Ok(mut env) = serde_json::from_str::<Map<String, Value>>(payload) else {
        return payload.to_owned();
    };
    let Some(body) = env.get_mut("body").and_then(Value::as_object_mut) else {
        return payload.to_owned();
    };
    let created = kind == "message.created";
    body.insert(
        "content".into(),
        Value::from(rec.content.clone().unwrap_or_default()),
    );
    let lists = [
        (
            "embeds",
            serde_json::to_value(&rec.embeds),
            rec.embeds.is_empty(),
        ),
        (
            "components",
            serde_json::to_value(&rec.components),
            rec.components.is_empty(),
        ),
    ];
    for (key, value, empty) in lists {
        let Ok(value) = value else { continue };
        // `message.created` leaves an empty list out; `message.updated` names a list only
        // when that edit changed it, and then gives the whole new list.
        if created && empty {
            body.remove(key);
        } else if created || body.contains_key(key) {
            body.insert(key.into(), value);
        }
    }
    if (created || body.contains_key("mentions"))
        && let Ok(value) = serde_json::to_value(&rec.mentions)
    {
        body.insert("mentions".into(), value);
    }
    if created && rec.wire_flags == 0 {
        body.remove("flags");
    } else if created || body.contains_key("flags") {
        body.insert("flags".into(), Value::from(rec.wire_flags));
    }
    serde_json::to_string(&env).unwrap_or_else(|_| payload.to_owned())
}

/// Events read per page while [`backfill`] sets subject ids.
const PAGE: i64 = 1_000;

/// Sets `subject_id` on every stored message event that lacks it and redacts the events of
/// every message already deleted, removed or edited, once: only while migration 0015's
/// `host_meta` row asks for it, which this removes. Returns `None` when it was not asked,
/// else the messages left as they were because their row does not decode (their events keep
/// their text; the caller reports them).
///
/// # Errors
/// SQLite errors.
pub fn backfill(conn: &Connection) -> rusqlite::Result<Option<usize>> {
    let asked = conn
        .query_row(
            "SELECT 1 FROM host_meta WHERE k = ?1",
            [BACKFILL_KEY],
            |_| Ok(()),
        )
        .optional()?;
    if asked.is_none() {
        return Ok(None);
    }
    let mut read = conn.prepare(
        "SELECT event_id, type, payload FROM events WHERE event_id > ?1 \
         AND stream = 'channel' AND subject_id IS NULL \
         AND type IN ('message.created', 'message.updated', 'message.deleted') \
         ORDER BY event_id LIMIT ?2",
    )?;
    let mut set = conn.prepare("UPDATE events SET subject_id = ?2 WHERE event_id = ?1")?;
    let mut after = 0_i64;
    loop {
        let page: Vec<(i64, String, String)> = read
            .query_map(params![after, PAGE], |row| {
                Ok((row.get(0)?, row.get(1)?, text(row.get(2)?)))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let Some(last) = page.last().map(|r| r.0) else {
            break;
        };
        after = last;
        for (id, kind, payload) in page {
            if let Some(m) = subject_of(&kind, &payload) {
                set.execute(params![id, m.as_bytes()])?;
            }
        }
    }
    // Messages deleted or edited, and messages whose row is gone.
    let targets: Vec<(CommunityId, MessageId)> = conn
        .prepare(&format!(
            "SELECT community_id, message_id FROM messages \
             WHERE deleted_at IS NOT NULL OR edited_at IS NOT NULL \
             UNION SELECT community_id, subject_id FROM events e \
             WHERE subject_id IS NOT NULL AND {WITH_TEXT} AND NOT EXISTS (\
                 SELECT 1 FROM messages m WHERE m.community_id = e.community_id \
                 AND m.message_id = e.subject_id)"
        ))?
        .query_map([], |row| Ok((sql::id(row, 0)?, sql::id(row, 1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut skipped = 0;
    for (c, m) in targets {
        match redact(conn, c, m) {
            Ok(_) => {}
            // One damaged row must not keep the host from starting.
            Err(rusqlite::Error::FromSqlConversionFailure(..)) => skipped += 1,
            Err(e) => return Err(e),
        }
    }
    conn.execute("DELETE FROM host_meta WHERE k = ?1", [BACKFILL_KEY])?;
    Ok(Some(skipped))
}
