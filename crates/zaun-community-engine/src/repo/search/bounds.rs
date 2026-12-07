//! What a search reads besides the index: a channel's history policy revisions, the DMs a
//! member takes part in and a channel's `max_count` retention edge, and the per-channel
//! [`Bound`]s the query joins on.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::model::HistoryAccess;

use crate::repo::channels::parse_history;
use crate::repo::sql;

/// One (channel, history policy revision) a search may read, and from where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    /// The channel.
    pub channel: ChannelId,
    /// The policy revision stamped on the messages this bound covers.
    pub rev: u64,
    /// Only messages with a higher `created_seq` (floor, policies, `max_count`).
    pub low: u64,
    /// Only messages accepted at or after this time, ms (`max_age_s`).
    pub since: u64,
    /// The member reads these messages whole; otherwise only those that concern it (a bot
    /// without `message_content`, §8.13).
    pub whole: bool,
}

/// `bounds` as the JSON array the search query reads: `[[hex channel, rev, low, since, whole]]`.
#[must_use]
pub fn json(bounds: &[Bound]) -> String {
    let rows: Vec<serde_json::Value> = bounds
        .iter()
        .map(|b| {
            let hex: String = b
                .channel
                .as_bytes()
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect();
            serde_json::json!([hex, b.rev, b.low, b.since, u8::from(b.whole)])
        })
        .collect();
    serde_json::Value::Array(rows).to_string()
}

/// Every history policy revision of `ch`, oldest first.
///
/// # Errors
/// SQLite errors, or a stored policy that does not decode.
pub fn revisions(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<Vec<(u64, HistoryAccess)>> {
    conn.prepare_cached(
        "SELECT rev, access, last_n FROM channel_history_policies \
         WHERE community_id = ?1 AND channel_id = ?2 ORDER BY rev",
    )?
    .query_map(params![c.as_bytes(), ch.as_bytes()], |row| {
        let access: String = row.get(1)?;
        let policy = parse_history(&access, row.get(2)?)
            .ok_or_else(|| sql::decode_error(1, rusqlite::types::Type::Text, "history"))?;
        Ok((sql::uint(row, 0)?, policy))
    })?
    .collect()
}

/// Every DM `m` takes part in, closed ones included (closing only hides it, §8.15).
///
/// # Errors
/// SQLite errors.
pub fn dms_of(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Vec<ChannelId>> {
    conn.prepare_cached(
        "SELECT channel_id FROM dm_channels \
         WHERE community_id = ?1 AND (member_id = ?2 OR bot_member = ?2)",
    )?
    .query_map(params![c.as_bytes(), m.as_bytes()], |row| sql::id(row, 0))?
    .collect()
}

/// The newest live message of `ch` beyond its newest `keep` (retention's `max_count`): it and
/// everything older is retention's to delete. `None` when the channel keeps them all.
///
/// # Errors
/// SQLite errors.
pub fn count_edge(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    keep: u64,
) -> rusqlite::Result<Option<u64>> {
    conn.prepare_cached(
        "SELECT created_seq FROM messages WHERE community_id = ?1 AND channel_id = ?2 \
         AND deleted_at IS NULL ORDER BY created_seq DESC LIMIT 1 OFFSET ?3",
    )?
    .query_row(
        params![c.as_bytes(), ch.as_bytes(), sql::int(keep)?],
        |row| sql::uint(row, 0),
    )
    .optional()
}
