//! `events`, `member_stream` and `outbox` (ADR-0007, ADR-0009).
//!
//! `events.payload` holds the accepted event envelope's JSON text **without** `sequence`:
//! a member-stream event has one sequence per recipient, so the sequence is added when the
//! event is rendered for a member.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, MessageId};

use crate::repo::sql;
use crate::repo::streams::text;
pub use crate::repo::streams::{StreamEvent, channel_range, member_range};

/// A pending outbox row with its event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// The host-wide event id.
    pub event_id: i64,
    /// The community.
    pub community: CommunityId,
    /// The channel and `channel_seq` of a channel-stream event; `None` for the member stream.
    pub channel: Option<(ChannelId, u64)>,
    /// The envelope JSON without `sequence`.
    pub payload: String,
}

/// Inserts an event and its pending outbox row; returns the event id.
///
/// # Errors
/// SQLite errors.
pub fn insert(
    conn: &Connection,
    c: CommunityId,
    channel: Option<(ChannelId, u64)>,
    kind: &str,
    payload: &str,
    now: u64,
) -> rusqlite::Result<i64> {
    insert_about(conn, c, channel, kind, payload, now, None)
}

/// [`insert`] for a channel event about message `subject` (`message.created`, `.updated`,
/// `.deleted`), which [`message_events`](crate::repo::message_events) finds again by it.
///
/// # Errors
/// SQLite errors.
pub fn insert_about(
    conn: &Connection,
    c: CommunityId,
    channel: Option<(ChannelId, u64)>,
    kind: &str,
    payload: &str,
    now: u64,
    subject: Option<MessageId>,
) -> rusqlite::Result<i64> {
    let stream = if channel.is_some() {
        "channel"
    } else {
        "member"
    };
    let (ch, seq) = match channel {
        Some((ch, seq)) => (Some(*ch.as_bytes()), Some(sql::int(seq)?)),
        None => (None, None),
    };
    conn.prepare_cached(
        "INSERT INTO events (community_id, stream, channel_id, channel_seq, type, payload, \
         created_at, subject_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        c.as_bytes(),
        stream,
        ch,
        seq,
        kind,
        payload.as_bytes(),
        sql::int(now)?,
        subject.as_ref().map(MessageId::as_bytes),
    ])?;
    let id = conn.last_insert_rowid();
    conn.prepare_cached(
        "INSERT INTO outbox (event_id, state, next_attempt_at) VALUES (?1, 'pending', ?2)",
    )?
    .execute(params![id, sql::int(now)?])?;
    Ok(id)
}

/// Journals event `event_id` as `member_seq` `seq` of member `m`.
///
/// # Errors
/// SQLite errors.
pub fn journal(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    seq: u64,
    event_id: i64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO member_stream (community_id, member_id, member_seq, event_id) \
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        sql::int(seq)?,
        event_id
    ])?;
    Ok(())
}

/// Up to `limit` pending outbox rows, in `event_id` order.
///
/// Read through the partial index of pending rows: without it SQLite walks the whole outbox
/// in `event_id` order, `done` rows included (kept for an hour), on every engine input.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn pending(conn: &Connection, limit: u32) -> rusqlite::Result<Vec<Pending>> {
    let mut stmt = conn.prepare_cached(
        "SELECT o.event_id, e.community_id, e.channel_id, e.channel_seq, e.payload \
         FROM outbox o INDEXED BY outbox_pending JOIN events e ON e.event_id = o.event_id \
         WHERE o.state = 'pending' ORDER BY o.event_id LIMIT ?1",
    )?;
    stmt.query_map([limit], |row| {
        let channel: Option<ChannelId> = sql::opt_id(row, 2)?;
        let seq = sql::opt_uint(row, 3)?;
        Ok(Pending {
            event_id: row.get(0)?,
            community: sql::id(row, 1)?,
            channel: channel.zip(seq),
            payload: text(row.get(4)?),
        })
    })?
    .collect()
}

/// Marks outbox rows handed off.
///
/// # Errors
/// SQLite errors.
pub fn mark_done(conn: &Connection, ids: &[i64], now: u64) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare_cached(
        "UPDATE outbox SET state = 'done', done_at = ?2, attempts = attempts + 1 \
         WHERE event_id = ?1",
    )?;
    for id in ids {
        stmt.execute(params![id, sql::int(now)?])?;
    }
    Ok(())
}

/// The members a member-stream event was journaled for, with their `member_seq`.
///
/// # Errors
/// SQLite errors.
pub fn recipients(conn: &Connection, event_id: i64) -> rusqlite::Result<Vec<(MemberId, u64)>> {
    let mut stmt =
        conn.prepare_cached("SELECT member_id, member_seq FROM member_stream WHERE event_id = ?1")?;
    stmt.query_map([event_id], |row| Ok((sql::id(row, 0)?, sql::uint(row, 1)?)))?
        .collect()
}
