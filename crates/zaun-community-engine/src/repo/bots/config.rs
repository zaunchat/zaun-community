//! `bot_config` (migration 0012): the values of a bot's declared settings, sealed under the
//! host key at rest (migration 0015, [`crate::db::secrets`]).

use std::collections::BTreeMap;

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{BotId, CommunityId};

use super::super::sql;

/// Bot `bot`'s values, by key.
///
/// # Errors
/// SQLite errors, including a sealed value that does not open under this host's key.
pub fn config(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
) -> rusqlite::Result<BTreeMap<String, String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT key, coalesce(CAST(value AS BLOB), \
         zaun_unseal('bot_config', community_id, bot_id, key, sealed)) \
         FROM bot_config WHERE community_id = ?1 AND bot_id = ?2",
    )?;
    stmt.query_map(params![c.as_bytes(), bot.as_bytes()], |r| {
        let bytes: Vec<u8> = r.get(1)?;
        let value = String::from_utf8(bytes).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Blob, e.into())
        })?;
        Ok((r.get(0)?, value))
    })?
    .collect()
}

/// Sets `key` of bot `bot` to `value`.
///
/// # Errors
/// SQLite errors.
pub fn set_config(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    key: &str,
    value: &str,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO bot_config (community_id, bot_id, key, sealed, updated_at) \
         VALUES (?1, ?2, ?3, zaun_seal('bot_config', ?1, ?2, ?3, CAST(?4 AS BLOB)), ?5) \
         ON CONFLICT (community_id, bot_id, key) DO UPDATE SET value = NULL, \
         sealed = excluded.sealed, updated_at = excluded.updated_at",
    )?
    .execute(params![
        c.as_bytes(),
        bot.as_bytes(),
        key,
        value,
        sql::int(now)?
    ])?;
    Ok(())
}

/// Clears `key` of bot `bot`.
///
/// # Errors
/// SQLite errors.
pub fn unset_config(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    key: &str,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "DELETE FROM bot_config WHERE community_id = ?1 AND bot_id = ?2 AND key = ?3",
    )?
    .execute(params![c.as_bytes(), bot.as_bytes(), key])?;
    Ok(())
}

/// Drops bot `bot`'s values for keys not in `declared`.
///
/// # Errors
/// SQLite errors.
pub fn retain_config(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    declared: &[&str],
) -> rusqlite::Result<()> {
    for key in config(conn, c, bot)?.keys() {
        if !declared.contains(&key.as_str()) {
            unset_config(conn, c, bot, key)?;
        }
    }
    Ok(())
}
