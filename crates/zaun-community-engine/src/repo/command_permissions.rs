//! `command_permissions` (migration 0031, specification §8.14 "Command permissions"): each
//! bot's per-command overrides and its bot-wide defaults (`command_id` X'').

use std::collections::HashMap;

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::command::object::{CommandOverride, CommandPermissions};
use zaun_community_protocol::ids::{BotId, CommandId, CommunityId};

use crate::repo::sql;

fn key(command: Option<CommandId>) -> Vec<u8> {
    command.map(|c| c.as_bytes().to_vec()).unwrap_or_default()
}

fn decode(text: &str, idx: usize) -> rusqlite::Result<Vec<CommandOverride>> {
    serde_json::from_str(text)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e)))
}

fn command_of(blob: &[u8]) -> rusqlite::Result<Option<CommandId>> {
    if blob.is_empty() {
        return Ok(None);
    }
    CommandId::from_slice(blob)
        .map(Some)
        .ok_or_else(|| sql::decode_error(0, Type::Blob, "command id of the wrong length"))
}

/// The overrides of `command` (`None`: the bot-wide defaults) of bot `bot`; empty when it has
/// none.
///
/// # Errors
/// SQLite errors, or a stored list that does not decode.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    command: Option<CommandId>,
) -> rusqlite::Result<Vec<CommandOverride>> {
    let text: Option<String> = conn
        .prepare_cached(
            "SELECT overrides FROM command_permissions \
             WHERE community_id = ?1 AND bot_id = ?2 AND command_id = ?3",
        )?
        .query_row(params![c.as_bytes(), bot.as_bytes(), key(command)], |r| {
            r.get(0)
        })
        .optional()?;
    text.map_or_else(|| Ok(Vec::new()), |t| decode(&t, 0))
}

/// Every override list of bot `bot`: the bot-wide one first, then by command id.
///
/// # Errors
/// SQLite errors, or a stored list that does not decode.
pub fn of_bot(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
) -> rusqlite::Result<Vec<CommandPermissions>> {
    conn.prepare_cached(
        "SELECT command_id, overrides FROM command_permissions \
         WHERE community_id = ?1 AND bot_id = ?2 ORDER BY command_id",
    )?
    .query_map(params![c.as_bytes(), bot.as_bytes()], |r| {
        let blob: Vec<u8> = r.get(0)?;
        let text: String = r.get(1)?;
        Ok(CommandPermissions {
            bot_id: bot,
            command_id: command_of(&blob)?,
            overrides: decode(&text, 1)?,
        })
    })?
    .collect()
}

/// Override lists by bot and command (`None`: bot-wide).
pub type ByCommand = HashMap<(BotId, Option<CommandId>), Vec<CommandOverride>>;

/// Every override list of `c`, by bot and command (`None`: bot-wide), for listing commands.
///
/// # Errors
/// SQLite errors, or a stored list that does not decode.
pub fn of_community(conn: &Connection, c: CommunityId) -> rusqlite::Result<ByCommand> {
    conn.prepare_cached(
        "SELECT bot_id, command_id, overrides FROM command_permissions WHERE community_id = ?1",
    )?
    .query_map(params![c.as_bytes()], |r| {
        let bot: BotId = sql::id(r, 0)?;
        let blob: Vec<u8> = r.get(1)?;
        let text: String = r.get(2)?;
        Ok(((bot, command_of(&blob)?), decode(&text, 2)?))
    })?
    .collect()
}

/// Replaces the overrides of `command` (`None`: bot-wide); an empty list removes the row.
///
/// # Errors
/// SQLite errors, serialisation errors.
pub fn set(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    command: Option<CommandId>,
    overrides: &[CommandOverride],
    now: u64,
) -> rusqlite::Result<()> {
    if overrides.is_empty() {
        conn.prepare_cached(
            "DELETE FROM command_permissions \
             WHERE community_id = ?1 AND bot_id = ?2 AND command_id = ?3",
        )?
        .execute(params![c.as_bytes(), bot.as_bytes(), key(command)])?;
        return Ok(());
    }
    let text = serde_json::to_string(overrides)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.prepare_cached(
        "INSERT INTO command_permissions (community_id, bot_id, command_id, overrides, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (community_id, bot_id, command_id) \
         DO UPDATE SET overrides = excluded.overrides, updated_at = excluded.updated_at",
    )?
    .execute(params![
        c.as_bytes(),
        bot.as_bytes(),
        key(command),
        text,
        i64::try_from(now).unwrap_or(i64::MAX)
    ])?;
    Ok(())
}

/// Drops the overrides of bot `bot`'s commands that its command list no longer has (after
/// `command.set`; a command that keeps its name keeps its id and its overrides).
///
/// # Errors
/// SQLite errors.
pub fn prune_missing(conn: &Connection, c: CommunityId, bot: BotId) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "DELETE FROM command_permissions \
         WHERE community_id = ?1 AND bot_id = ?2 AND length(command_id) = 16 \
           AND command_id NOT IN \
             (SELECT command_id FROM app_commands WHERE community_id = ?1 AND bot_id = ?2)",
    )?
    .execute(params![c.as_bytes(), bot.as_bytes()])
}
