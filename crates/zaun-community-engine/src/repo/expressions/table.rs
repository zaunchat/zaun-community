//! The `expressions` rows, read as [`Expression`] objects; writes are in `write.rs`.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::object::{Expression, ExpressionKind};
use zaun_community_protocol::ids::{CommunityId, ExpressionId};

use crate::repo::sql::{decode_error, id};

pub(super) const COLUMNS: &str = "expression_id, kind, name, animated, media_type, sha3_256, size, width, \
    height, description, tag, created_at";

pub(super) const fn kind_text(kind: ExpressionKind) -> &'static str {
    match kind {
        ExpressionKind::Emoji => "emoji",
        ExpressionKind::Sticker => "sticker",
    }
}

fn int<T: TryFrom<i64>>(row: &Row<'_>, idx: usize) -> rusqlite::Result<T> {
    T::try_from(row.get::<_, i64>(idx)?).map_err(|_| decode_error(idx, Type::Integer, "range"))
}

fn read(row: &Row<'_>) -> rusqlite::Result<Expression> {
    let kind = match row.get::<_, String>(1)?.as_str() {
        "emoji" => ExpressionKind::Emoji,
        "sticker" => ExpressionKind::Sticker,
        _ => return Err(decode_error(1, Type::Text, "expression kind")),
    };
    Ok(Expression {
        expression_id: id(row, 0)?,
        kind,
        name: row.get(2)?,
        animated: row.get(3)?,
        mime: row.get(4)?,
        sha3_256: row.get(5)?,
        size: int(row, 6)?,
        width: int(row, 7)?,
        height: int(row, 8)?,
        description: row.get(9)?,
        tag: row.get(10)?,
        created_at: int(row, 11)?,
    })
}

/// One expression.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    x: ExpressionId,
) -> rusqlite::Result<Option<Expression>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM expressions WHERE community_id = ?1 AND expression_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), x.as_bytes()], read)
    .optional()
}

/// The whole catalogue, in id order (the order snapshot pages follow).
///
/// # Errors
/// SQLite errors.
pub fn list(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<Expression>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM expressions WHERE community_id = ?1 ORDER BY expression_id"
    ))?
    .query_map([c.as_bytes()], read)?
    .collect()
}

/// Whether another expression of `kind` (not `except`) is called `name`.
///
/// # Errors
/// SQLite errors.
pub fn name_taken(
    conn: &Connection,
    c: CommunityId,
    kind: ExpressionKind,
    name: &str,
    except: Option<ExpressionId>,
) -> rusqlite::Result<bool> {
    let except = except.map(|x| x.as_bytes().to_vec()).unwrap_or_default();
    conn.prepare_cached(
        "SELECT 1 FROM expressions WHERE community_id = ?1 AND kind = ?2 AND name = ?3 \
         AND expression_id != ?4",
    )?
    .query_row(params![c.as_bytes(), kind_text(kind), name, except], |_| {
        Ok(())
    })
    .optional()
    .map(|r| r.is_some())
}

/// How many expressions of `kind` the community has.
///
/// # Errors
/// SQLite errors.
pub fn count(conn: &Connection, c: CommunityId, kind: ExpressionKind) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT count(*) FROM expressions WHERE community_id = ?1 AND kind = ?2",
        params![c.as_bytes(), kind_text(kind)],
        |r| int(r, 0),
    )
}

/// The bytes the community's images take: each image once, however many expressions use it.
///
/// # Errors
/// SQLite errors.
pub fn bytes_used(conn: &Connection, c: CommunityId) -> rusqlite::Result<u64> {
    conn.query_row(
        "SELECT coalesce(sum(size), 0) FROM \
         (SELECT DISTINCT sha3_256, size FROM expressions WHERE community_id = ?1)",
        [c.as_bytes()],
        |r| int(r, 0),
    )
}

/// The size and media type of an image some expression of the community uses.
///
/// # Errors
/// SQLite errors.
pub fn has_hash(
    conn: &Connection,
    c: CommunityId,
    sha3: &[u8],
) -> rusqlite::Result<Option<(u64, String)>> {
    conn.prepare_cached(
        "SELECT size, media_type FROM expressions WHERE community_id = ?1 AND sha3_256 = ?2 LIMIT 1",
    )?
    .query_row(params![c.as_bytes(), sha3], |r| Ok((int(r, 0)?, r.get(1)?)))
    .optional()
}

/// The size and media type of image `sha3` when an expression, a member avatar or banner, or
/// a community picture of the community uses it: the images `expression.fetch` serves and the sweep keeps.
///
/// # Errors
/// SQLite errors.
pub fn image(
    conn: &Connection,
    c: CommunityId,
    sha3: &[u8],
) -> rusqlite::Result<Option<(u64, String)>> {
    if let Some(found) = has_hash(conn, c, sha3)? {
        return Ok(Some(found));
    }
    if let Some(found) = crate::repo::members::avatar::image(conn, c, sha3)? {
        return Ok(Some(found));
    }
    if let Some(found) = crate::repo::members::profile::image(conn, c, sha3)? {
        return Ok(Some(found));
    }
    crate::repo::communities::pictures::image(conn, c, sha3)
}
