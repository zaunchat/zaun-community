//! `app_commands` (migration 0006, specification §8.14): each bot's application commands,
//! stored as their JSON without ids.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::object::ApplicationCommand;
use zaun_community_protocol::ids::{BotId, CommandId, CommunityId};

use super::sql;

fn decode(row: &Row<'_>) -> rusqlite::Result<ApplicationCommand> {
    let bot: BotId = sql::id(row, 0)?;
    let id: CommandId = sql::id(row, 1)?;
    let text: String = row.get(2)?;
    let mut cmd: ApplicationCommand = serde_json::from_str(&text)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(2, Type::Text, Box::new(e)))?;
    cmd.command_id = Some(id);
    cmd.bot_id = Some(bot);
    Ok(cmd)
}

const SELECT: &str = "SELECT a.bot_id, a.command_id, a.body FROM app_commands a";

/// The commands of the bots of `c` that serve members, with `bot_id` and `command_id`, by bot
/// then name. A bot with an update waiting in `pending_approval` keeps serving its current
/// version, so its commands stay listed.
///
/// # Errors
/// SQLite errors, or a stored command that does not decode.
pub fn list_enabled(
    conn: &Connection,
    c: CommunityId,
) -> rusqlite::Result<Vec<ApplicationCommand>> {
    conn.prepare_cached(&format!(
        "{SELECT} JOIN bots b ON b.community_id = a.community_id AND b.bot_id = a.bot_id \
         WHERE a.community_id = ?1 AND b.state IN ('enabled', 'pending_approval') ORDER BY a.bot_id, a.kind, a.name"
    ))?
    .query_map(params![c.as_bytes()], decode)?
    .collect()
}

/// The commands of bot `bot`, with ids.
///
/// # Errors
/// SQLite errors, or a stored command that does not decode.
pub fn of_bot(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
) -> rusqlite::Result<Vec<ApplicationCommand>> {
    conn.prepare_cached(&format!(
        "{SELECT} WHERE a.community_id = ?1 AND a.bot_id = ?2 ORDER BY a.kind, a.name"
    ))?
    .query_map(params![c.as_bytes(), bot.as_bytes()], decode)?
    .collect()
}

/// Command `id` of `c`, with its bot.
///
/// # Errors
/// SQLite errors, or a stored command that does not decode.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    id: CommandId,
) -> rusqlite::Result<Option<ApplicationCommand>> {
    conn.prepare_cached(&format!(
        "{SELECT} WHERE a.community_id = ?1 AND a.command_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), id.as_bytes()], decode)
    .optional()
}

/// Replaces bot `bot`'s commands with `commands`. A command whose `(type, name)` existed
/// keeps its id; new ones take ids from `fresh`. Returns the stored list with ids.
///
/// # Errors
/// SQLite errors, serialisation errors, or `fresh` failing.
pub fn replace(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    commands: &[ApplicationCommand],
    mut fresh: impl FnMut() -> rusqlite::Result<CommandId>,
) -> rusqlite::Result<Vec<ApplicationCommand>> {
    let old = of_bot(conn, c, bot)?;
    conn.prepare_cached("DELETE FROM app_commands WHERE community_id = ?1 AND bot_id = ?2")?
        .execute(params![c.as_bytes(), bot.as_bytes()])?;
    let mut out = Vec::with_capacity(commands.len());
    for cmd in commands {
        let kept = old
            .iter()
            .find(|o| o.kind == cmd.kind && o.name == cmd.name);
        let id = match kept.and_then(|o| o.command_id) {
            Some(id) => id,
            None => fresh()?,
        };
        let mut stored = cmd.clone();
        stored.command_id = None;
        stored.bot_id = None;
        let body = serde_json::to_string(&stored)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        conn.prepare_cached(
            "INSERT INTO app_commands (community_id, bot_id, command_id, kind, name, body) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?
        .execute(params![
            c.as_bytes(),
            bot.as_bytes(),
            id.as_bytes(),
            u8::from(cmd.kind),
            cmd.name,
            body
        ])?;
        stored.command_id = Some(id);
        stored.bot_id = Some(bot);
        out.push(stored);
    }
    Ok(out)
}
