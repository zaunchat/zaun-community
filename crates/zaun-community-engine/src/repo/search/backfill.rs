//! Migration 0025's backfill: the text of every live message already stored goes into
//! `message_fts`, [`BATCH`] messages per statement, in `doc` (time) order.

use rusqlite::{Connection, OptionalExtension, params};

/// Messages indexed per statement: one FTS5 flush's worth, so memory stays bounded however
/// large the history.
const BATCH: i64 = 5_000;

/// Indexes the text of every `message_search` row (the migration gave each live message
/// one) in batches of [`BATCH`] docs.
///
/// # Errors
/// SQLite errors.
pub(crate) fn backfill(conn: &Connection) -> rusqlite::Result<()> {
    let mut insert = conn.prepare(
        "INSERT INTO message_fts (rowid, body) \
         SELECT s.doc, m.content FROM message_search s \
         JOIN messages m ON m.community_id = s.community_id AND m.message_id = s.message_id \
         WHERE s.doc > ?1 AND s.doc <= ?2",
    )?;
    let mut edge = conn
        .prepare("SELECT doc FROM message_search WHERE doc > ?1 ORDER BY doc LIMIT 1 OFFSET ?2")?;
    let last: Option<i64> =
        conn.query_row("SELECT max(doc) FROM message_search", [], |r| r.get(0))?;
    let Some(last) = last else { return Ok(()) };
    let mut done = i64::MIN;
    while done < last {
        let end: Option<i64> = edge
            .query_row(params![done, BATCH - 1], |r| r.get(0))
            .optional()?;
        let end = end.unwrap_or(last);
        insert.execute(params![done, end])?;
        done = end;
    }
    Ok(())
}
