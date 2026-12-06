//! `dm_channels` and `member_settings` (migration 0008, specification §8.15).

mod settings;

pub use settings::{bot_grants, dms_from_bots, set_dms_from_bots};

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::repo::sql;

/// A DM: the bot's member and the person's, and who has it open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmRow {
    /// The channel.
    pub channel_id: ChannelId,
    /// The bot's member.
    pub bot_member: MemberId,
    /// The person.
    pub member_id: MemberId,
    /// Who opened it first.
    pub opened_by: MemberId,
    /// When.
    pub created_at: u64,
    /// The bot closed it.
    pub bot_closed: bool,
    /// The person closed it.
    pub member_closed: bool,
    /// The person has written in it.
    pub member_spoke: bool,
}

impl DmRow {
    /// Both participants, sorted by id bytes (the wire order).
    #[must_use]
    pub fn participants(&self) -> [MemberId; 2] {
        let (a, b) = (self.bot_member, self.member_id);
        if a.as_bytes() <= b.as_bytes() {
            [a, b]
        } else {
            [b, a]
        }
    }

    /// Whether `m` closed it (or is not in it).
    #[must_use]
    pub fn closed_for(&self, m: MemberId) -> bool {
        if m == self.bot_member {
            self.bot_closed
        } else if m == self.member_id {
            self.member_closed
        } else {
            true
        }
    }
}

const COLUMNS: &str = "channel_id, bot_member, member_id, opened_by, created_at, bot_closed, \
    member_closed, member_spoke";

fn decode(r: &Row<'_>) -> rusqlite::Result<DmRow> {
    Ok(DmRow {
        channel_id: sql::id(r, 0)?,
        bot_member: sql::id(r, 1)?,
        member_id: sql::id(r, 2)?,
        opened_by: sql::id(r, 3)?,
        created_at: sql::uint(r, 4)?,
        bot_closed: r.get(5)?,
        member_closed: r.get(6)?,
        member_spoke: r.get(7)?,
    })
}

/// Inserts a new DM (its `channels` row exists already).
///
/// # Errors
/// SQLite errors, a duplicate pair.
pub fn insert(conn: &Connection, c: CommunityId, row: &DmRow) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO dm_channels (community_id, {COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0, 0)"
    ))?
    .execute(params![
        c.as_bytes(),
        row.channel_id.as_bytes(),
        row.bot_member.as_bytes(),
        row.member_id.as_bytes(),
        row.opened_by.as_bytes(),
        sql::int(row.created_at)?,
    ])?;
    Ok(())
}

/// The DM in channel `ch`, if `ch` is one.
///
/// # Errors
/// SQLite errors.
pub fn get(conn: &Connection, c: CommunityId, ch: ChannelId) -> rusqlite::Result<Option<DmRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM dm_channels WHERE community_id = ?1 AND channel_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), ch.as_bytes()], decode)
    .optional()
}

/// The DM between `bot_member` and `member`, if any.
///
/// # Errors
/// SQLite errors.
pub fn by_pair(
    conn: &Connection,
    c: CommunityId,
    bot_member: MemberId,
    member: MemberId,
) -> rusqlite::Result<Option<DmRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM dm_channels WHERE community_id = ?1 AND bot_member = ?2 \
         AND member_id = ?3"
    ))?
    .query_row(
        params![c.as_bytes(), bot_member.as_bytes(), member.as_bytes()],
        decode,
    )
    .optional()
}

/// The DMs `m` has open, by channel id.
///
/// # Errors
/// SQLite errors.
pub fn open_of(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Vec<DmRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM dm_channels WHERE community_id = ?1 AND \
         ((bot_member = ?2 AND bot_closed = 0) OR (member_id = ?2 AND member_closed = 0)) \
         ORDER BY channel_id"
    ))?;
    let rows = stmt.query_map(params![c.as_bytes(), m.as_bytes()], decode)?;
    rows.collect()
}

/// Opens or closes the DM for one side (`bot`: the bot's side, else the person's).
///
/// # Errors
/// SQLite errors.
pub fn set_closed(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    bot: bool,
    closed: bool,
) -> rusqlite::Result<()> {
    let column = if bot { "bot_closed" } else { "member_closed" };
    conn.prepare_cached(&format!(
        "UPDATE dm_channels SET {column} = ?3 WHERE community_id = ?1 AND channel_id = ?2"
    ))?
    .execute(params![c.as_bytes(), ch.as_bytes(), closed])?;
    Ok(())
}

/// Notes that the person wrote in the DM (it is no longer unsolicited).
///
/// # Errors
/// SQLite errors.
pub fn mark_spoke(conn: &Connection, c: CommunityId, ch: ChannelId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE dm_channels SET member_spoke = 1 WHERE community_id = ?1 AND channel_id = ?2",
    )?
    .execute(params![c.as_bytes(), ch.as_bytes()])?;
    Ok(())
}

/// DMs `bot_member` opened at or after `since`.
///
/// # Errors
/// SQLite errors.
pub fn opened_since(
    conn: &Connection,
    c: CommunityId,
    bot_member: MemberId,
    since: u64,
) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "SELECT count(*) FROM dm_channels WHERE community_id = ?1 AND bot_member = ?2 \
         AND opened_by = ?2 AND created_at >= ?3",
    )?
    .query_row(
        params![c.as_bytes(), bot_member.as_bytes(), sql::int(since)?],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
}

/// Messages `author` wrote in channel `ch` at or after `since`.
///
/// # Errors
/// SQLite errors.
pub fn messages_since(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    author: MemberId,
    since: u64,
) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "SELECT count(*) FROM messages WHERE community_id = ?1 AND channel_id = ?2 \
         AND author_member_id = ?3 AND created_at >= ?4",
    )?
    .query_row(
        params![
            c.as_bytes(),
            ch.as_bytes(),
            author.as_bytes(),
            sql::int(since)?
        ],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
}
