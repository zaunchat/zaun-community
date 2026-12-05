//! Per-(member, channel) and per-member delivery state: read floors (ADR-0014), slowmode
//! (§8.7) and acknowledged cursors (`delivery_state`, ADR-0009).

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use super::sql;

/// Sets the member's first readable `channel_seq` in `ch` (`floor_seq`; the §10.6 floor is
/// `floor_seq − 1`) when it gains access to the channel whose head is then `head`. The
/// access sequence (`access_seq`) only ever rises to `head`: messages stamped `since_joined`
/// or `none` at or below it stay hidden whatever the floor becomes.
///
/// # Errors
/// SQLite errors.
pub fn set_floor(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    ch: ChannelId,
    floor_seq: u64,
    head: u64,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO member_channel_floor (community_id, member_id, channel_id, floor_seq, set_at, \
         access_seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (community_id, member_id, channel_id) \
         DO UPDATE SET floor_seq = excluded.floor_seq, set_at = excluded.set_at, \
         access_seq = max(access_seq, excluded.access_seq)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        ch.as_bytes(),
        sql::int(floor_seq.max(1))?,
        sql::int(now)?,
        sql::int(head)?
    ])?;
    Ok(())
}

/// The member's stored `floor_seq` in `ch`; `None` when missing (read as the head: fail closed).
/// The statement is cached (read per recipient by the distributor).
///
/// # Errors
/// SQLite errors.
pub fn floor(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    ch: ChannelId,
) -> rusqlite::Result<Option<u64>> {
    conn.prepare_cached(
        "SELECT floor_seq FROM member_channel_floor \
         WHERE community_id = ?1 AND member_id = ?2 AND channel_id = ?3",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes(), ch.as_bytes()], |row| {
        sql::uint(row, 0)
    })
    .optional()
}

/// The member's stored `(floor_seq, access_seq)` in `ch`; `None` when missing.
///
/// # Errors
/// SQLite errors.
pub fn floor_and_access(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    ch: ChannelId,
) -> rusqlite::Result<Option<(u64, u64)>> {
    conn.prepare_cached(
        "SELECT floor_seq, access_seq FROM member_channel_floor \
         WHERE community_id = ?1 AND member_id = ?2 AND channel_id = ?3",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes(), ch.as_bytes()], |row| {
        Ok((sql::uint(row, 0)?, sql::uint(row, 1)?))
    })
    .optional()
}

/// A new session of member `m` (§10.6): in every channel whose history is `none`, the floor
/// and the access sequence rise to the channel's head, so only what is posted from now on is
/// readable. One statement over the member's floors in `none` channels only.
///
/// # Errors
/// SQLite errors.
pub fn start_none_sessions(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE member_channel_floor AS f SET \
         floor_seq = max(f.floor_seq, k.next_seq), access_seq = max(f.access_seq, k.next_seq - 1) \
         FROM channel_counters AS k, channels AS ch \
         WHERE f.community_id = ?1 AND f.member_id = ?2 \
         AND k.community_id = f.community_id AND k.channel_id = f.channel_id \
         AND ch.community_id = f.community_id AND ch.channel_id = f.channel_id \
         AND ch.history_access = 'none'",
    )?
    .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(())
}

/// Raises every member's access sequence in `ch` to `head` (a channel leaving `none`, §10.6):
/// what was posted under `none` stays hidden from history, as the stricter policy wins.
///
/// # Errors
/// SQLite errors.
pub fn raise_access(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    head: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE member_channel_floor SET access_seq = max(access_seq, ?3) \
         WHERE community_id = ?1 AND channel_id = ?2",
    )?
    .execute(params![c.as_bytes(), ch.as_bytes(), sql::int(head)?])?;
    Ok(())
}

/// The time of the member's last accepted message in `ch`.
///
/// # Errors
/// SQLite errors.
pub fn slowmode_last(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    m: MemberId,
) -> rusqlite::Result<Option<u64>> {
    conn.prepare_cached(
        "SELECT last_ms FROM slowmode_state WHERE community_id = ?1 AND channel_id = ?2 \
         AND member_id = ?3",
    )?
    .query_row(params![c.as_bytes(), ch.as_bytes(), m.as_bytes()], |row| {
        sql::uint(row, 0)
    })
    .optional()
}

/// Records an accepted message for slowmode.
///
/// # Errors
/// SQLite errors.
pub fn slowmode_touch(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    m: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO slowmode_state (community_id, channel_id, member_id, last_ms) \
         VALUES (?1, ?2, ?3, ?4) ON CONFLICT (community_id, channel_id, member_id) \
         DO UPDATE SET last_ms = excluded.last_ms",
    )?
    .execute(params![
        c.as_bytes(),
        ch.as_bytes(),
        m.as_bytes(),
        sql::int(now)?
    ])?;
    Ok(())
}

/// Creates the member's delivery row if missing.
///
/// # Errors
/// SQLite errors.
pub fn create(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO delivery_state (community_id, member_id) VALUES (?1, ?2) \
         ON CONFLICT DO NOTHING",
    )?
    .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(())
}

/// Records an acknowledgement: the member cursor and the channel cursors, each only moving
/// forward. Channel cursors are stored as a canonical list of `channel_id ‖ seq (u64 BE)`
/// sorted by channel id.
///
/// # Errors
/// SQLite errors.
pub fn record_ack(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    member_seq: u64,
    channels: &[(ChannelId, u64)],
    now: u64,
) -> rusqlite::Result<()> {
    let stored: Vec<u8> = conn
        .prepare_cached(
            "SELECT acked_channels FROM delivery_state WHERE community_id = ?1 AND member_id = ?2",
        )?
        .query_row(params![c.as_bytes(), m.as_bytes()], |row| row.get(0))
        .optional()?
        .unwrap_or_default();
    let mut merged: BTreeMap<[u8; 16], u64> = stored
        .as_chunks::<24>()
        .0
        .iter()
        .filter_map(|e| {
            let (ch, seq) = e.split_first_chunk::<16>()?;
            Some((*ch, u64::from_be_bytes(seq.try_into().ok()?)))
        })
        .collect();
    for (ch, seq) in channels {
        let e = merged.entry(*ch.as_bytes()).or_insert(0);
        *e = (*e).max(*seq);
    }
    let blob: Vec<u8> = merged
        .into_iter()
        .flat_map(|(ch, seq)| ch.into_iter().chain(seq.to_be_bytes()))
        .collect();
    conn.prepare_cached(
        "UPDATE delivery_state SET acked_member_seq = max(acked_member_seq, ?3), \
         acked_channels = ?4, last_ack_at = ?5, last_active_at = ?5 \
         WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        sql::int(member_seq)?,
        blob,
        sql::int(now)?
    ])?;
    Ok(())
}
