//! `automod_rules` and `automod_revisions` (specification §8.17). A rule's trigger, actions
//! and exempt lists are kept as their wire JSON.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::object::{AutomodRule, AutomodTriggerKind};
use zaun_community_protocol::ids::{AutomodRuleId, CommunityId};

use crate::repo::sql::{decode_error, id, int};

const COLUMNS: &str = "rule_id, name, enabled, trigger, actions, exempt_roles, exempt_channels, \
    creator_id, created_at, updated_at";

fn json<T: serde::de::DeserializeOwned>(row: &Row<'_>, idx: usize) -> rusqlite::Result<T> {
    let text: String = row.get(idx)?;
    serde_json::from_str(&text).map_err(|_| decode_error(idx, Type::Text, "automod JSON"))
}

fn time(row: &Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    u64::try_from(row.get::<_, i64>(idx)?).map_err(|_| decode_error(idx, Type::Integer, "range"))
}

fn read(row: &Row<'_>) -> rusqlite::Result<AutomodRule> {
    Ok(AutomodRule {
        rule_id: id(row, 0)?,
        name: row.get(1)?,
        enabled: row.get(2)?,
        trigger: json(row, 3)?,
        actions: json(row, 4)?,
        exempt_roles: json(row, 5)?,
        exempt_channels: json(row, 6)?,
        creator_id: id(row, 7)?,
        created_at: time(row, 8)?,
        updated_at: time(row, 9)?,
    })
}

const fn kind_text(kind: AutomodTriggerKind) -> &'static str {
    match kind {
        AutomodTriggerKind::Keyword => "keyword",
        AutomodTriggerKind::MentionSpam => "mention_spam",
        AutomodTriggerKind::Links => "links",
        AutomodTriggerKind::MemberProfile => "member_profile",
    }
}

fn text<T: serde::Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Every rule of `c`, in creation order.
///
/// # Errors
/// SQLite errors.
pub fn list(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<AutomodRule>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM automod_rules WHERE community_id = ?1 ORDER BY created_at, rowid"
    ))?
    .query_map([c.as_bytes()], read)?
    .collect()
}

/// One rule.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    r: AutomodRuleId,
) -> rusqlite::Result<Option<AutomodRule>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM automod_rules WHERE community_id = ?1 AND rule_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), r.as_bytes()], read)
    .optional()
}

/// How many rules `c` has.
///
/// # Errors
/// SQLite errors.
pub fn count(conn: &Connection, c: CommunityId) -> rusqlite::Result<usize> {
    let n: i64 = conn
        .prepare_cached("SELECT count(*) FROM automod_rules WHERE community_id = ?1")?
        .query_row([c.as_bytes()], |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(usize::MAX))
}

/// Inserts `rule`, or replaces the row of its id.
///
/// # Errors
/// SQLite errors.
pub fn put(conn: &Connection, c: CommunityId, rule: &AutomodRule) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO automod_rules (community_id, rule_id, name, enabled, trigger_kind, trigger, \
         actions, exempt_roles, exempt_channels, creator_id, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
         ON CONFLICT (community_id, rule_id) DO UPDATE SET name = excluded.name, \
         enabled = excluded.enabled, trigger_kind = excluded.trigger_kind, \
         trigger = excluded.trigger, actions = excluded.actions, \
         exempt_roles = excluded.exempt_roles, exempt_channels = excluded.exempt_channels, \
         updated_at = excluded.updated_at",
    )?
    .execute(params![
        c.as_bytes(),
        rule.rule_id.as_bytes(),
        rule.name,
        rule.enabled,
        kind_text(rule.trigger.kind()),
        text(&rule.trigger)?,
        text(&rule.actions)?,
        text(&rule.exempt_roles)?,
        text(&rule.exempt_channels)?,
        rule.creator_id.as_bytes(),
        int(rule.created_at)?,
        int(rule.updated_at)?,
    ])?;
    bump(conn, c)
}

/// Deletes a rule; whether it existed.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, r: AutomodRuleId) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached("DELETE FROM automod_rules WHERE community_id = ?1 AND rule_id = ?2")?
        .execute(params![c.as_bytes(), r.as_bytes()])?;
    if n > 0 {
        bump(conn, c)?;
    }
    Ok(n > 0)
}

/// The revision of `c`'s rules (0 before any change on this host).
///
/// # Errors
/// SQLite errors.
pub fn revision(conn: &Connection, c: CommunityId) -> rusqlite::Result<u64> {
    let rev: Option<i64> = conn
        .prepare_cached("SELECT rev FROM automod_revisions WHERE community_id = ?1")?
        .query_row([c.as_bytes()], |r| r.get(0))
        .optional()?;
    Ok(rev.and_then(|r| u64::try_from(r).ok()).unwrap_or(0))
}

/// Takes the next revision of `c`'s rules.
fn bump(conn: &Connection, c: CommunityId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO automod_revisions (community_id, rev) VALUES (?1, 1) \
         ON CONFLICT (community_id) DO UPDATE SET rev = rev + 1",
    )?
    .execute([c.as_bytes()])?;
    Ok(())
}
