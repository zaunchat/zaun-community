//! The `message.search` statements: a page of hits and the capped count of all of them.
//!
//! With words the index drives the join (`CROSS JOIN` fixes the order) and streams rowids,
//! which are docs, so newest- and oldest-first need no sort. Without words SQLite picks the
//! path (a community's docs in order, or an author's messages). Every access condition is in
//! the statement, so `LIMIT` and the count only ever see readable messages. Relevance pages
//! here as newest first: the caller ranks a pool of the newest matches itself
//! (`service::messages::search_rank`), never with FTS5's `bm25()`, whose statistics span the
//! host-wide index.

use rusqlite::{Connection, params_from_iter};
use zaun_community_protocol::command::message::SearchSort;

use crate::repo::messages::{COLUMNS, MessageRecord, decode};
use crate::repo::search::filter::{Filter, Sql, conditions, match_expr, with_bounds};

/// Bits of a doc below its acceptance time (migration 0023).
const DOC_SHIFT: u32 = 20;

/// The exclusive doc range of messages accepted strictly between `after` and `before` (ms).
#[must_use]
pub fn doc_range(after: Option<u64>, before: Option<u64>) -> (i64, i64) {
    let first_doc = |ms: u64| {
        i64::try_from(ms)
            .ok()
            .and_then(|ms| ms.checked_mul(1 << DOC_SHIFT))
            .unwrap_or(i64::MAX)
    };
    let low = after.map_or(i64::MIN, |a| {
        first_doc(a.saturating_add(1)).saturating_sub(1)
    });
    let high = before.map_or(i64::MAX, first_doc);
    (low, high)
}

/// The statement up to its `ORDER BY`: `SELECT <select> FROM … WHERE …`.
fn body(f: &Filter<'_>, select: &str, docs: (i64, i64)) -> Sql {
    let mut sql = Sql::default();
    with_bounds(&mut sql, f);
    sql.push(&format!("SELECT {select} FROM "));
    match match_expr(f.terms) {
        Some(expr) => {
            sql.push(
                "message_fts f CROSS JOIN message_search s CROSS JOIN messages m \
                 CROSS JOIN bound b WHERE s.doc = f.rowid",
            );
            sql.arg(" AND message_fts MATCH ?", expr.into());
            sql.arg(" AND f.rowid > ?", docs.0.into());
            sql.arg(" AND f.rowid < ?", docs.1.into());
        }
        None => {
            sql.push("message_search s JOIN messages m JOIN bound b WHERE 1");
            sql.arg(" AND s.doc > ?", docs.0.into());
            sql.arg(" AND s.doc < ?", docs.1.into());
        }
    }
    conditions(&mut sql, f);
    sql
}

/// How many messages match, counted up to `cap + 1`: above `cap` the caller says "more".
///
/// # Errors
/// SQLite errors, `SQLITE_INTERRUPT` when the search's budget ran out.
pub fn count(conn: &Connection, f: &Filter<'_>, cap: u32) -> rusqlite::Result<u32> {
    let mut sql = body(f, "1", f.docs);
    sql.text = format!("SELECT count(*) FROM ({} LIMIT ?)", sql.text);
    sql.args.push(i64::from(cap).saturating_add(1).into());
    conn.prepare(&sql.text)?
        .query_row(params_from_iter(sql.args), |r| r.get(0))
}

/// Where a page starts: past a doc (newest, oldest) or after a number of hits (relevance).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// The first page.
    First,
    /// After this doc in the page's order.
    After(i64),
    /// After this many hits.
    Skip(u64),
}

/// Up to `limit` hits in `sort` order from `start`, each with its doc.
///
/// # Errors
/// SQLite errors, `SQLITE_INTERRUPT` when the search's budget ran out.
pub fn page(
    conn: &Connection,
    f: &Filter<'_>,
    sort: SearchSort,
    start: Start,
    limit: u32,
) -> rusqlite::Result<Vec<(i64, MessageRecord)>> {
    let words = !f.terms.is_empty();
    let (mut low, mut high) = f.docs;
    match (sort, start) {
        (SearchSort::Oldest, Start::After(d)) => low = low.max(d),
        (SearchSort::Newest | SearchSort::Relevance, Start::After(d)) => high = high.min(d),
        _ => {}
    }
    let columns: Vec<String> = COLUMNS
        .split(',')
        .map(|c| format!("m.{}", c.trim()))
        .collect();
    let select = format!("{}, s.doc", columns.join(", "));
    let mut sql = body(f, &select, (low, high));
    let key = if words { "f.rowid" } else { "s.doc" };
    sql.push(&match sort {
        SearchSort::Oldest => format!(" ORDER BY {key}"),
        SearchSort::Newest | SearchSort::Relevance => format!(" ORDER BY {key} DESC"),
    });
    sql.arg(" LIMIT ?", i64::from(limit).into());
    let skip = match start {
        Start::Skip(n) => i64::try_from(n).unwrap_or(i64::MAX),
        Start::First | Start::After(_) => 0,
    };
    sql.arg(" OFFSET ?", skip.into());
    let mut stmt = conn.prepare(&sql.text)?;
    let doc_idx = columns.len();
    stmt.query_map(params_from_iter(sql.args), |row| {
        Ok((row.get(doc_idx)?, decode(row)?))
    })?
    .collect()
}
