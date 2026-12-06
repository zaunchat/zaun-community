//! `bots` and `bot_packages` (migration 0006, specification §8.13).

mod config;
mod packages;
mod queries;
mod row;
mod secret;
mod wants;

pub use config::{config, retain_config, set_config, unset_config};
pub use packages::{delete_package_if_unused, package, put_package};
pub use queries::{commands_of, disable_all, mark_member, runs};
pub use row::BotRow;
pub use secret::{secret, set_secret};
pub use wants::wants_event;

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{BotId, CommunityId, MemberId};

use super::sql;

const COLUMNS: &str = "bot_id, member_id, role_id, kind, app_id, name, description, version, \
    publisher, signed, package_sha3, previous_sha3, pending_sha3, manifest, pending_manifest, \
    grants, state, installed_at, installed_by, updated_at, granted_at, source_kind, \
    source_registry_id, source_registry_name, pending_source_kind, pending_source_registry_id, \
    pending_source_registry_name";

/// `col = excluded.col` for every column but the key: an update keeps what [`BotRow`] does
/// not carry (the member secret) and never deletes the row, so nothing cascades.
fn update_set() -> String {
    COLUMNS
        .split(", ")
        .filter(|c| *c != "bot_id")
        .map(|c| format!("{c} = excluded.{c}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Inserts `row` in `community`, or updates the bot's row in place.
///
/// # Errors
/// SQLite errors (unknown member, duplicate `app_id` or member).
pub fn save(conn: &Connection, community: CommunityId, row: &BotRow) -> rusqlite::Result<()> {
    let grants = serde_json::to_string(&row.grants)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let (kind, registry, name) = row::source_columns(row.source.as_ref());
    let (p_kind, p_registry, p_name) = row::source_columns(row.pending_source.as_ref());
    conn.prepare_cached(&format!(
        "INSERT INTO bots (community_id, {COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, \
         ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, \
         ?23, ?24, ?25, ?26, ?27, ?28) \
         ON CONFLICT (community_id, bot_id) DO UPDATE SET {}",
        update_set()
    ))?
    .execute(params![
        community.as_bytes(),
        row.bot_id.as_bytes(),
        row.member_id.as_bytes(),
        row.role_id.as_ref().map(|r| r.as_bytes().to_vec()),
        row::kind_str(row.kind),
        row.app_id,
        row.name,
        row.description,
        row.version,
        row.publisher.as_ref().map(|p| p.as_bytes().to_vec()),
        row.signed,
        row.package_sha3.map(|h| h.to_vec()),
        row.previous_sha3.map(|h| h.to_vec()),
        row.pending_sha3.map(|h| h.to_vec()),
        row.manifest,
        row.pending_manifest,
        grants,
        row::state_str(row.state),
        sql::int(row.installed_at)?,
        row.installed_by.as_ref().map(|m| m.as_bytes().to_vec()),
        sql::int(row.updated_at)?,
        sql::int(row.granted_at)?,
        kind,
        registry,
        name,
        p_kind,
        p_registry,
        p_name,
    ])?;
    Ok(())
}

/// Bot `bot` of `community`.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(
    conn: &Connection,
    community: CommunityId,
    bot: BotId,
) -> rusqlite::Result<Option<BotRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM bots WHERE community_id = ?1 AND bot_id = ?2"
    ))?
    .query_row(params![community.as_bytes(), bot.as_bytes()], row::decode)
    .optional()
}

/// The bot of member `member`, if it is one.
///
/// # Errors
/// SQLite errors.
pub fn of_member(
    conn: &Connection,
    community: CommunityId,
    member: MemberId,
) -> rusqlite::Result<Option<BotRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM bots WHERE community_id = ?1 AND member_id = ?2"
    ))?
    .query_row(
        params![community.as_bytes(), member.as_bytes()],
        row::decode,
    )
    .optional()
}

/// Whether `app_id` is installed in `community`.
///
/// # Errors
/// SQLite errors.
pub fn app_installed(
    conn: &Connection,
    community: CommunityId,
    app_id: &str,
) -> rusqlite::Result<bool> {
    conn.prepare_cached("SELECT 1 FROM bots WHERE community_id = ?1 AND app_id = ?2")?
        .exists(params![community.as_bytes(), app_id])
}

/// Every bot of `community`, oldest first.
///
/// # Errors
/// SQLite errors.
pub fn list(conn: &Connection, community: CommunityId) -> rusqlite::Result<Vec<BotRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM bots WHERE community_id = ?1 ORDER BY installed_at, bot_id"
    ))?;
    stmt.query_map([community.as_bytes()], row::decode)?
        .collect()
}

/// A bot by id in any community (hosted bots' local connections name only the bot).
///
/// # Errors
/// SQLite errors.
pub fn find(conn: &Connection, bot: BotId) -> rusqlite::Result<Option<(CommunityId, BotRow)>> {
    conn.prepare_cached(&format!(
        "SELECT community_id, {COLUMNS} FROM bots WHERE bot_id = ?1"
    ))?
    .query_row([bot.as_bytes()], |r| {
        Ok((sql::id(r, 0)?, row::decode_at(r, 1)?))
    })
    .optional()
}

/// Every enabled hosted bot of every community.
///
/// # Errors
/// SQLite errors.
pub fn enabled_hosted(conn: &Connection) -> rusqlite::Result<Vec<(CommunityId, BotRow)>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT community_id, {COLUMNS} FROM bots WHERE kind = 'hosted' AND state IN \
         ('enabled', 'pending_approval') ORDER BY installed_at"
    ))?;
    stmt.query_map([], |r| Ok((sql::id(r, 0)?, row::decode_at(r, 1)?)))?
        .collect()
}

/// Every hosted bot of every community, in any state.
///
/// # Errors
/// SQLite errors.
pub fn all_hosted(conn: &Connection) -> rusqlite::Result<Vec<(CommunityId, BotRow)>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT community_id, {COLUMNS} FROM bots WHERE kind = 'hosted' ORDER BY installed_at"
    ))?;
    stmt.query_map([], |r| Ok((sql::id(r, 0)?, row::decode_at(r, 1)?)))?
        .collect()
}

/// Deletes bot `bot` (its commands and interactions cascade).
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, community: CommunityId, bot: BotId) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM bots WHERE community_id = ?1 AND bot_id = ?2")?
        .execute(params![community.as_bytes(), bot.as_bytes()])?;
    Ok(())
}
