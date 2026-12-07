//! Writes to the `expressions` rows: insert, the editable fields, delete.

use rusqlite::{Connection, params};
use zaun_community_protocol::command::object::Expression;
use zaun_community_protocol::ids::{CommunityId, ExpressionId};

use super::table::{COLUMNS, kind_text};

fn sql_int(v: u64) -> rusqlite::Result<i64> {
    i64::try_from(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))
}

/// Inserts `e`.
///
/// # Errors
/// SQLite errors.
pub fn insert(conn: &Connection, c: CommunityId, e: &Expression) -> rusqlite::Result<()> {
    conn.execute(
        &format!("INSERT INTO expressions (community_id, {COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
        params![
            c.as_bytes(),
            e.expression_id.as_bytes(),
            kind_text(e.kind),
            e.name,
            e.animated,
            e.mime,
            e.sha3_256,
            sql_int(e.size)?,
            e.width,
            e.height,
            e.description,
            e.tag,
            sql_int(e.created_at)?,
        ],
    )?;
    Ok(())
}

/// Writes `e`'s name, description and tag.
///
/// # Errors
/// SQLite errors.
pub fn update(conn: &Connection, c: CommunityId, e: &Expression) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE expressions SET name = ?3, description = ?4, tag = ?5 \
         WHERE community_id = ?1 AND expression_id = ?2",
        params![
            c.as_bytes(),
            e.expression_id.as_bytes(),
            e.name,
            e.description,
            e.tag
        ],
    )?;
    Ok(())
}

/// Deletes an expression; its image goes to the trash when nothing else uses it (trigger).
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, x: ExpressionId) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM expressions WHERE community_id = ?1 AND expression_id = ?2",
        params![c.as_bytes(), x.as_bytes()],
    )?;
    Ok(())
}
