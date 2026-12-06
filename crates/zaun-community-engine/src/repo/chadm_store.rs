//! SQL of channel administration (specification §8.2, permissions §2.4, ADR-0014): the
//! channel row, history policy revisions, overrides and floors.
//!
//! Mounted under `service::channel_admin` (the shared `repo/mod.rs` is not edited), so the
//! integer conversions of `repo::sql` are repeated here.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId};
use zaun_community_protocol::model::HistoryAccess;

use crate::repo::channels::{ChannelRecord, history_text, typing_text};

/// A `u64` as SQLite's `i64`.
fn int(v: u64) -> rusqlite::Result<i64> {
    i64::try_from(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Writes every mutable column of `rec` (kind and creation time never change).
///
/// # Errors
/// SQLite errors (`CHECK`s, foreign keys).
pub(super) fn update(
    conn: &Connection,
    c: CommunityId,
    rec: &ChannelRecord,
) -> rusqlite::Result<()> {
    let (access, last_n) = history_text(rec.history);
    conn.execute(
        "UPDATE channels SET name = ?3, topic = ?4, parent_id = ?5, position = ?6, \
         sync_with_parent = ?7, slowmode_s = ?8, locked = ?9, retention_s = ?10, \
         history_access = ?11, history_last_n = ?12, history_policy_rev = ?13, \
         config = json_patch(config, ?14), typing = ?15, retention_count = ?16 \
         WHERE community_id = ?1 AND channel_id = ?2",
        params![
            c.as_bytes(),
            rec.channel_id.as_bytes(),
            rec.name,
            rec.topic,
            rec.parent_id.as_ref().map(ChannelId::as_bytes),
            rec.position,
            rec.sync_with_parent,
            rec.slowmode_s,
            rec.locked,
            rec.retention_s.map(int).transpose()?,
            access,
            last_n,
            int(rec.history_rev)?,
            serde_json::json!({ "user_limit": rec.user_limit }).to_string(),
            typing_text(rec.typing),
            rec.retention_count.map(int).transpose()?,
        ],
    )?;
    Ok(())
}

/// Records history policy revision `rev` (messages reference it, ADR-0014).
///
/// # Errors
/// SQLite errors.
pub(super) fn add_policy(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    (rev, history): (u64, HistoryAccess),
    now: u64,
) -> rusqlite::Result<()> {
    let (access, last_n) = history_text(history);
    conn.execute(
        "INSERT INTO channel_history_policies (community_id, channel_id, rev, access, last_n, \
         created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            c.as_bytes(),
            ch.as_bytes(),
            int(rev)?,
            access,
            last_n,
            int(now)?
        ],
    )?;
    Ok(())
}

/// Raises every floor in `ch` to just above the channel's head when the member gained
/// access (`set_at`), for a switch to `since_joined` or `none` (§10.6). Never lowers.
// SPEC: floors are set at access time only; the head at that time is recovered as the
// highest message or channel-stream event sequence accepted at or before `set_at`, so the
// stricter policy hides what preceded the member's access (fail closed on equal times).
// Later events about earlier messages stay above the floor (read-side filtering).
///
/// # Errors
/// SQLite errors.
pub(super) fn raise_floors_to_access(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE member_channel_floor SET floor_seq = max(floor_seq, 1 + max(\
         coalesce((SELECT max(m.created_seq) FROM messages m WHERE m.community_id = ?1 \
          AND m.channel_id = ?2 AND m.created_at <= member_channel_floor.set_at), 0), \
         coalesce((SELECT max(e.channel_seq) FROM events e WHERE e.community_id = ?1 \
          AND e.channel_id = ?2 AND e.created_at <= member_channel_floor.set_at), 0))) \
         WHERE community_id = ?1 AND channel_id = ?2",
        params![c.as_bytes(), ch.as_bytes()],
    )?;
    Ok(())
}

/// Deletes every override stored on `ch`.
///
/// # Errors
/// SQLite errors.
pub(super) fn clear_overrides(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM permission_overwrites WHERE community_id = ?1 AND channel_id = ?2",
        params![c.as_bytes(), ch.as_bytes()],
    )?;
    Ok(())
}

/// Deletes channel `ch`; its overrides, floors, counters, policies, messages, slowmode and
/// landing invitations go with it (`ON DELETE CASCADE`), and so do its channel-stream events
/// (which carry its messages' text but have no foreign key to it).
///
/// # Errors
/// SQLite errors (a child still pointing at it).
pub(super) fn delete(conn: &Connection, c: CommunityId, ch: ChannelId) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM events WHERE community_id = ?1 AND channel_id = ?2",
        params![c.as_bytes(), ch.as_bytes()],
    )?;
    conn.execute(
        "DELETE FROM channels WHERE community_id = ?1 AND channel_id = ?2",
        params![c.as_bytes(), ch.as_bytes()],
    )?;
    Ok(())
}
