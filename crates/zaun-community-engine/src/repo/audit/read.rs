//! Reads of the `audit_log` table for `audit.list` (specification §8.8). Rows are written by
//! `repo::audit::insert`.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{AuditId, ChannelId, CommunityId, MemberId};

/// One stored audit entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRow {
    /// The internal order (never sent).
    pub seq: i64,
    /// The entry id.
    pub audit_id: AuditId,
    /// Who acted; `None` when the host itself did (a timer).
    pub actor: Option<MemberId>,
    /// The §8.8 action name.
    pub action: String,
    /// The `target_kind` column.
    pub target_kind: String,
    /// The target id bytes.
    pub target_id: Option<Vec<u8>>,
    /// The channel concerned.
    pub channel_id: Option<ChannelId>,
    /// The moderator's reason.
    pub reason: Option<String>,
    /// `{"field": [old, new]}` JSON text.
    pub changes: String,
    /// Time, ms.
    pub at: u64,
}

/// The `seq` of entry `id` of `c`, if it exists.
///
/// # Errors
/// SQLite errors.
pub fn seq_of(conn: &Connection, c: CommunityId, id: AuditId) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT seq FROM audit_log WHERE community_id = ?1 AND audit_id = ?2",
        params![c.as_bytes(), id.as_bytes()],
        |row| row.get(0),
    )
    .optional()
}

/// Up to `limit` entries of `c` with `seq < below`, newest first, as `filter` keeps them.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn below(
    conn: &Connection,
    c: CommunityId,
    below: i64,
    filter: &Filter<'_>,
    limit: u32,
) -> rusqlite::Result<Vec<AuditRow>> {
    let mut stmt = conn.prepare(
        "SELECT seq, audit_id, actor_member_id, action, target_kind, target_id, channel_id, \
         reason, changes, created_at FROM audit_log \
         WHERE community_id = ?1 AND seq < ?2 AND (?3 IS NULL OR action = ?3) \
         AND (?5 IS NULL OR actor_member_id = ?5) AND (?6 IS NULL OR target_id = ?6) \
         ORDER BY seq DESC LIMIT ?4",
    )?;
    let actor = filter.actor.map(|m| m.as_bytes().to_vec());
    stmt.query_map(
        params![
            c.as_bytes(),
            below,
            filter.action,
            limit,
            actor,
            filter.target
        ],
        decode,
    )?
    .collect()
}

/// What `audit.list` keeps: one action, one actor, one target.
#[derive(Debug, Clone, Copy, Default)]
pub struct Filter<'a> {
    /// Only this action.
    pub action: Option<&'a str>,
    /// Only entries this member made.
    pub actor: Option<MemberId>,
    /// Only entries about this target id (its stored bytes).
    pub target: Option<&'a [u8]>,
}

fn bad(idx: usize, ty: Type) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(idx, ty, "undecodable audit column".into())
}

fn decode(row: &Row<'_>) -> rusqlite::Result<AuditRow> {
    let blob = |idx: usize| -> rusqlite::Result<Vec<u8>> { row.get(idx) };
    let actor: Option<Vec<u8>> = row.get(2)?;
    let channel: Option<Vec<u8>> = row.get(6)?;
    let at: i64 = row.get(9)?;
    Ok(AuditRow {
        seq: row.get(0)?,
        audit_id: AuditId::from_slice(&blob(1)?).ok_or_else(|| bad(1, Type::Blob))?,
        actor: actor
            .map(|b| MemberId::from_slice(&b).ok_or_else(|| bad(2, Type::Blob)))
            .transpose()?,
        action: row.get(3)?,
        target_kind: row.get(4)?,
        target_id: row.get(5)?,
        channel_id: channel
            .map(|b| ChannelId::from_slice(&b).ok_or_else(|| bad(6, Type::Blob)))
            .transpose()?,
        reason: row.get(7)?,
        changes: row.get(8)?,
        at: u64::try_from(at).map_err(|_| bad(9, Type::Integer))?,
    })
}
