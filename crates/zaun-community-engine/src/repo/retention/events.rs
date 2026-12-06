//! Pruning the event log (`schema.md`, "Retention and eviction"; specification §10.2, §12):
//! the channel stream after 30 days or the channel's `retention_s`, the member journal after
//! 30 days or beyond 10 000 rows per member. Each stream loses a prefix only, and its
//! counters' `low_seq` rises past it in the same transaction, so an older cursor gets
//! `RESYNC_REQUIRED`.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::limits::{MEMBER_STREAM_EVENTS, MEMBER_STREAM_RETENTION_MS};

use crate::repo::retention::sweep::limit;
use crate::repo::retention::{BATCH, CHANNEL_STREAM_MS};
use crate::repo::sql;

/// Channel-stream events past their retention: the oldest host-wide past
/// [`CHANNEL_STREAM_MS`], then those of channels whose `retention_s` is shorter.
pub(super) fn channel(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    let cut = now.saturating_sub(CHANNEL_STREAM_MS);
    let due: BTreeSet<(CommunityId, ChannelId)> = conn
        .prepare_cached(
            "SELECT community_id, channel_id FROM events \
             WHERE created_at < ?1 AND stream = 'channel' ORDER BY created_at LIMIT ?2",
        )?
        .query_map(params![sql::int(cut)?, limit()], |row| {
            Ok((sql::id(row, 0)?, sql::id(row, 1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for (c, ch) in due {
        if n >= BATCH {
            break;
        }
        n += prune_channel(conn, c, ch, cut, BATCH - n)?;
    }
    let shorter: Vec<(CommunityId, ChannelId, u64)> = conn
        .prepare_cached(
            "SELECT community_id, channel_id, retention_s FROM channels \
             WHERE retention_s IS NOT NULL AND retention_s < ?1",
        )?
        .query_map([sql::int(CHANNEL_STREAM_MS / 1_000)?], |row| {
            Ok((sql::id(row, 0)?, sql::id(row, 1)?, sql::uint(row, 2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (c, ch, keep_s) in shorter {
        if n >= BATCH {
            break;
        }
        let cut = now.saturating_sub(keep_s.saturating_mul(1_000));
        n += prune_channel(conn, c, ch, cut, BATCH - n)?;
    }
    Ok(n)
}

/// Deletes the oldest events of `ch` created before `cut` (among its `room` oldest) and
/// raises its `low_seq` past them.
fn prune_channel(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    cut: u64,
    room: usize,
) -> rusqlite::Result<usize> {
    // Most passes find nothing due: look at the oldest event alone first.
    let oldest: Option<u64> = conn
        .prepare_cached(
            "SELECT created_at FROM events WHERE community_id = ?1 AND channel_id = ?2 \
             ORDER BY channel_seq LIMIT 1",
        )?
        .query_row(params![c.as_bytes(), ch.as_bytes()], |row| {
            sql::uint(row, 0)
        })
        .optional()?;
    if oldest.is_none_or(|t| t >= cut) {
        return Ok(0);
    }
    let last: Option<i64> = conn
        .prepare_cached(
            "SELECT max(channel_seq) FROM (SELECT channel_seq, created_at FROM events \
             WHERE community_id = ?1 AND channel_id = ?2 ORDER BY channel_seq LIMIT ?4) \
             WHERE created_at < ?3",
        )?
        .query_row(
            params![c.as_bytes(), ch.as_bytes(), sql::int(cut)?, room as i64],
            |row| row.get(0),
        )?;
    let Some(last) = last else {
        return Ok(0);
    };
    let n = conn
        .prepare_cached(
            "DELETE FROM events WHERE community_id = ?1 AND channel_id = ?2 AND channel_seq <= ?3",
        )?
        .execute(params![c.as_bytes(), ch.as_bytes(), last])?;
    conn.prepare_cached(
        "UPDATE channel_counters SET low_seq = max(low_seq, ?3 + 1) \
         WHERE community_id = ?1 AND channel_id = ?2",
    )?
    .execute(params![c.as_bytes(), ch.as_bytes(), last])?;
    Ok(n)
}

/// Member journal rows of events older than [`MEMBER_STREAM_RETENTION_MS`], with those
/// events. An event an undelivered outbox row still needs is kept.
pub(super) fn member_age(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    let cut = now.saturating_sub(MEMBER_STREAM_RETENTION_MS);
    let old: Vec<i64> = conn
        .prepare_cached(
            "SELECT event_id FROM events e WHERE created_at < ?1 AND stream = 'member' \
             AND NOT EXISTS (SELECT 1 FROM outbox o \
                 WHERE o.event_id = e.event_id AND o.state = 'pending') \
             ORDER BY created_at LIMIT ?2",
        )?
        .query_map(params![sql::int(cut)?, limit()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // The highest journal row of those events per member: everything up to it goes. An
    // event sent to every member has as many rows: the batch ends once they reach BATCH.
    let mut upto: BTreeMap<(CommunityId, MemberId), u64> = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut rows_seen = 0;
    {
        let mut stmt = conn.prepare_cached(
            "SELECT community_id, member_id, member_seq FROM member_stream WHERE event_id = ?1",
        )?;
        for id in old {
            if rows_seen >= BATCH {
                break;
            }
            let rows = stmt.query_map([id], |row| {
                Ok((sql::id(row, 0)?, sql::id(row, 1)?, sql::uint(row, 2)?))
            })?;
            for row in rows {
                let (c, m, seq) = row?;
                let e = upto.entry((c, m)).or_insert(0);
                *e = (*e).max(seq);
                rows_seen += 1;
            }
            ids.insert(id);
        }
    }
    let mut n = 0;
    for ((c, m), seq) in upto {
        n += cut_journal(conn, c, m, seq.saturating_add(1), &mut ids)?;
    }
    Ok(n + drop_unreferenced(conn, &ids)?)
}

/// Journal rows beyond [`MEMBER_STREAM_EVENTS`] per member, oldest first.
pub(super) fn member_size(conn: &Connection, _now: u64) -> rusqlite::Result<usize> {
    let cap = sql::int(MEMBER_STREAM_EVENTS)?;
    let over: Vec<(CommunityId, MemberId, u64, u64)> = conn
        .prepare_cached(
            "SELECT community_id, member_id, next_seq, low_seq FROM member_counters \
             WHERE next_seq - low_seq > ?1 LIMIT ?2",
        )?
        .query_map(params![cap, limit()], |row| {
            Ok((
                sql::id(row, 0)?,
                sql::id(row, 1)?,
                sql::uint(row, 2)?,
                sql::uint(row, 3)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut ids = BTreeSet::new();
    let mut n = 0;
    for (c, m, next, low) in over {
        if n >= BATCH {
            break;
        }
        let keep_from = next.saturating_sub(MEMBER_STREAM_EVENTS);
        let room = (BATCH - n) as u64;
        n += cut_journal(
            conn,
            c,
            m,
            keep_from.min(low.saturating_add(room)),
            &mut ids,
        )?;
    }
    Ok(n + drop_unreferenced(conn, &ids)?)
}

/// Deletes member `m`'s journal rows below `low`, raises its `low_seq` to `low`, and adds
/// the events they named to `ids`. Returns the rows deleted.
fn cut_journal(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    low: u64,
    ids: &mut BTreeSet<i64>,
) -> rusqlite::Result<usize> {
    let low = sql::int(low)?;
    let gone: Vec<i64> = conn
        .prepare_cached(
            "DELETE FROM member_stream WHERE community_id = ?1 AND member_id = ?2 \
             AND member_seq < ?3 RETURNING event_id",
        )?
        .query_map(params![c.as_bytes(), m.as_bytes(), low], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    conn.prepare_cached(
        "UPDATE member_counters SET low_seq = max(low_seq, ?3) \
         WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), low])?;
    let n = gone.len();
    ids.extend(gone);
    Ok(n)
}

/// Deletes the member-stream events of `ids` that no journal row and no undelivered outbox
/// row references any more.
fn drop_unreferenced(conn: &Connection, ids: &BTreeSet<i64>) -> rusqlite::Result<usize> {
    let mut stmt = conn.prepare_cached(
        "DELETE FROM events WHERE event_id = ?1 AND stream = 'member' \
         AND NOT EXISTS (SELECT 1 FROM member_stream WHERE event_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM outbox WHERE event_id = ?1 AND state = 'pending')",
    )?;
    let mut n = 0;
    for id in ids {
        n += stmt.execute([id])?;
    }
    Ok(n)
}
