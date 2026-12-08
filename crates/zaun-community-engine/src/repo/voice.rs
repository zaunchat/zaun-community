//! The `voice_participants` and `voice_moderation` tables (specification §8.12).

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, VoiceSessionId};

use crate::repo::sql;

/// One member's stay in a voice channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticipantRecord {
    /// The member.
    pub member: MemberId,
    /// The voice channel.
    pub channel: ChannelId,
    /// The connection that joined; the stay ends with it.
    pub conn_id: i64,
    /// The stay.
    pub session: VoiceSessionId,
    /// The member's opaque key package.
    pub key_package: Vec<u8>,
    /// Self-mute.
    pub self_mute: bool,
    /// Self-deafen.
    pub self_deaf: bool,
    /// The `can_speak` last announced.
    pub can_speak: bool,
    /// Camera video on (needs `STREAM`).
    pub self_video: bool,
    /// Screen share on (needs `STREAM`).
    pub self_stream: bool,
    /// When the stay began.
    pub joined_at: u64,
}

const COLUMNS: &str = "member_id, channel_id, conn_id, voice_session, key_package, self_mute, \
    self_deaf, can_speak, joined_at, self_video, self_stream";

fn decode(row: &Row<'_>) -> rusqlite::Result<ParticipantRecord> {
    Ok(ParticipantRecord {
        member: sql::id(row, 0)?,
        channel: sql::id(row, 1)?,
        conn_id: row.get(2)?,
        session: sql::id(row, 3)?,
        key_package: row.get(4)?,
        self_mute: row.get(5)?,
        self_deaf: row.get(6)?,
        can_speak: row.get(7)?,
        joined_at: sql::uint(row, 8)?,
        self_video: row.get(9)?,
        self_stream: row.get(10)?,
    })
}

/// Ends every stay (the engine opens with nobody connected).
///
/// # Errors
/// SQLite errors.
pub fn clear(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM voice_participants", [])?;
    Ok(())
}

/// Inserts a stay, replacing the member's previous one.
///
/// # Errors
/// SQLite errors.
pub fn insert(conn: &Connection, c: CommunityId, p: &ParticipantRecord) -> rusqlite::Result<()> {
    conn.execute(
        &format!("INSERT OR REPLACE INTO voice_participants (community_id, {COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)"),
        params![
            c.as_bytes(),
            p.member.as_bytes(),
            p.channel.as_bytes(),
            p.conn_id,
            p.session.as_bytes(),
            p.key_package,
            p.self_mute,
            p.self_deaf,
            p.can_speak,
            sql::int(p.joined_at)?,
            p.self_video,
            p.self_stream,
        ],
    )?;
    Ok(())
}

/// Member `m`'s stay.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<ParticipantRecord>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM voice_participants WHERE community_id = ?1 AND member_id = ?2"
        ),
        params![c.as_bytes(), m.as_bytes()],
        decode,
    )
    .optional()
}

/// The stays in channel `ch`, oldest first.
///
/// # Errors
/// SQLite errors.
pub fn in_channel(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<Vec<ParticipantRecord>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM voice_participants WHERE community_id = ?1 AND channel_id = ?2 \
         ORDER BY joined_at, member_id"
    ))?;
    stmt.query_map(params![c.as_bytes(), ch.as_bytes()], decode)?
        .collect()
}

/// Every stay in community `c`.
///
/// # Errors
/// SQLite errors.
pub fn of_community(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<ParticipantRecord>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM voice_participants WHERE community_id = ?1 \
         ORDER BY channel_id, joined_at, member_id"
    ))?;
    stmt.query_map(params![c.as_bytes()], decode)?.collect()
}

/// The communities with at least one stay.
///
/// # Errors
/// SQLite errors.
pub fn communities(conn: &Connection) -> rusqlite::Result<Vec<CommunityId>> {
    let mut stmt = conn.prepare_cached("SELECT DISTINCT community_id FROM voice_participants")?;
    stmt.query_map([], |row| sql::id(row, 0))?.collect()
}

/// Ends member `m`'s stay; whether there was one.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "DELETE FROM voice_participants WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
    )? > 0)
}

/// Sets the self-mute and self-deafen of `m`'s stay.
///
/// # Errors
/// SQLite errors.
pub fn set_self(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    mute: bool,
    deaf: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE voice_participants SET self_mute = ?3, self_deaf = ?4 \
         WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), mute, deaf],
    )?;
    Ok(())
}

/// Sets the camera video and screen share of `m`'s stay.
///
/// # Errors
/// SQLite errors.
pub fn set_media(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    video: bool,
    stream: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE voice_participants SET self_video = ?3, self_stream = ?4 \
         WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), video, stream],
    )?;
    Ok(())
}

/// Records the `can_speak` announced for `m`.
///
/// # Errors
/// SQLite errors.
pub fn set_can_speak(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    can_speak: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE voice_participants SET can_speak = ?3 WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), can_speak],
    )?;
    Ok(())
}

/// Server mute and deafen of `m`; `(false, false)` when never set.
///
/// # Errors
/// SQLite errors.
pub fn moderation(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<(bool, bool)> {
    Ok(conn
        .query_row(
            "SELECT server_mute, server_deaf FROM voice_moderation \
             WHERE community_id = ?1 AND member_id = ?2",
            params![c.as_bytes(), m.as_bytes()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or((false, false)))
}

/// Sets the server mute and deafen of `m` (the row goes when both are off).
///
/// # Errors
/// SQLite errors.
pub fn set_moderation(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    (mute, deaf): (bool, bool),
    now: u64,
) -> rusqlite::Result<()> {
    if !mute && !deaf {
        conn.execute(
            "DELETE FROM voice_moderation WHERE community_id = ?1 AND member_id = ?2",
            params![c.as_bytes(), m.as_bytes()],
        )?;
        return Ok(());
    }
    conn.execute(
        "INSERT INTO voice_moderation (community_id, member_id, server_mute, server_deaf, \
         updated_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (community_id, member_id) \
         DO UPDATE SET server_mute = ?3, server_deaf = ?4, updated_at = ?5",
        params![c.as_bytes(), m.as_bytes(), mute, deaf, sql::int(now)?],
    )?;
    Ok(())
}
