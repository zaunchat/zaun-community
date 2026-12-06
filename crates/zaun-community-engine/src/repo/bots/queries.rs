//! Reads of bots' commands, the member flag and whether a bot runs.

use rusqlite::{Connection, params};
use zaun_community_protocol::command::object::{ApplicationCommand, BotKind, BotState};
use zaun_community_protocol::ids::{BotId, CommunityId, MemberId};

use crate::repo::bots::BotRow;
use crate::repo::sql;

/// The stored commands of `bot`, with ids and `bot_id` (read-only; `command.set` writes them).
///
/// # Errors
/// SQLite errors; a stored body that does not decode is skipped.
pub fn commands_of(
    conn: &Connection,
    community: CommunityId,
    bot: BotId,
) -> rusqlite::Result<Vec<ApplicationCommand>> {
    let mut stmt = conn.prepare_cached(
        "SELECT command_id, body FROM app_commands WHERE community_id = ?1 AND bot_id = ?2 \
         ORDER BY kind, name",
    )?;
    let rows = stmt.query_map(params![community.as_bytes(), bot.as_bytes()], |r| {
        Ok((sql::id(r, 0)?, r.get::<_, String>(1)?))
    })?;
    let mut out = Vec::new();
    for item in rows {
        let (id, body) = item?;
        if let Ok(mut cmd) = serde_json::from_str::<ApplicationCommand>(&body) {
            cmd.command_id = Some(id);
            cmd.bot_id = Some(bot);
            out.push(cmd);
        }
    }
    Ok(out)
}

/// Whether the row is a hosted bot that should be running.
#[must_use]
pub const fn runs(row: &BotRow) -> bool {
    matches!(row.kind, BotKind::Hosted)
        && matches!(row.state, BotState::Enabled | BotState::PendingApproval)
}

/// Disables every bot of `c` that is not already disabled (an imported community's bots).
///
/// # Errors
/// SQLite errors.
pub fn disable_all(conn: &Connection, community: CommunityId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE bots SET state = 'disabled' WHERE community_id = ?1 AND state <> 'disabled'",
    )?
    .execute(params![community.as_bytes()])?;
    Ok(())
}

/// Sets or clears `members.bot_id` of member `m`.
///
/// # Errors
/// SQLite errors.
pub fn mark_member(
    conn: &Connection,
    community: CommunityId,
    m: MemberId,
    bot: Option<BotId>,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE members SET bot_id = ?3 WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![
        community.as_bytes(),
        m.as_bytes(),
        bot.map(|b| b.as_bytes().to_vec())
    ])?;
    Ok(())
}
