//! A read-only look at the `bots` row of a member, for interactions (§8.14).

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{BotId, CommunityId, MemberId};

use super::super::sql;

/// What interactions need of a bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRow {
    /// The bot.
    pub bot_id: BotId,
    /// Its member.
    pub member_id: MemberId,
    /// `enabled`, `disabled`, `pending_approval` or `crashed`.
    pub state: String,
}

impl BotRow {
    /// Whether the bot runs and may answer: enabled, or running its current version while an
    /// update waits in `pending_approval`.
    #[must_use]
    pub fn enabled(&self) -> bool {
        matches!(self.state.as_str(), "enabled" | "pending_approval")
    }
}

fn decode(row: &Row<'_>) -> rusqlite::Result<BotRow> {
    Ok(BotRow {
        bot_id: sql::id(row, 0)?,
        member_id: sql::id(row, 1)?,
        state: row.get(2)?,
    })
}

/// The bot that member `m` is, if any.
///
/// # Errors
/// SQLite errors.
pub fn bot_of_member(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<BotRow>> {
    conn.prepare_cached(
        "SELECT bot_id, member_id, state FROM bots WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], decode)
    .optional()
}

/// Bot `bot` of `c`.
///
/// # Errors
/// SQLite errors.
pub fn bot(conn: &Connection, c: CommunityId, bot: BotId) -> rusqlite::Result<Option<BotRow>> {
    conn.prepare_cached(
        "SELECT bot_id, member_id, state FROM bots WHERE community_id = ?1 AND bot_id = ?2",
    )?
    .query_row(params![c.as_bytes(), bot.as_bytes()], decode)
    .optional()
}

/// Whether member `m` has a bound connection now.
///
/// # Errors
/// SQLite errors.
pub fn connected(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT 1 FROM connections WHERE community_id = ?1 AND member_id = ?2 AND state = 'bound'",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |_| Ok(()))
    .optional()
    .map(|r| r.is_some())
}
