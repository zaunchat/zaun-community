//! Structural properties of the migrated schema, read back from SQLite itself
//! (`sqlite_master`, `pragma_table_list`, `pragma_table_info`, `pragma_foreign_key_list`).
#![allow(clippy::unwrap_used)]

use crate::common;

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

/// Host-wide tables with no `community_id` at all.
const HOST_WIDE: [&str; 3] = ["host_meta", "outbox", "rate_counters"];

/// The FTS5 search index (migration 0025) and the shadow tables SQLite makes for it: SQLite's
/// own format, never STRICT, keyed by `message_search.doc`, which carries the community.
const SEARCH_INDEX: [&str; 5] = [
    "message_fts",
    "message_fts_config",
    "message_fts_data",
    "message_fts_docsize",
    "message_fts_idx",
];

/// Foreign keys between two community-owned tables that are not composite on
/// `community_id`, contrary to `schema.md` "Tenant isolation". Reported as a schema.md issue;
/// listed here so any new one fails this test.
const NON_COMPOSITE_EXCEPTIONS: [(&str, &str); 1] = [("member_stream", "events")];

/// `(child table, parent table, [(from, to)])` for every foreign key.
fn foreign_keys(c: &Connection, table: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut stmt = c
        .prepare("SELECT id, \"table\", \"from\", \"to\" FROM pragma_foreign_key_list(?1) ORDER BY id, seq")
        .unwrap();
    let rows = stmt
        .query_map([table], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get(2)?,
                r.get(3)?,
            ))
        })
        .unwrap();
    let mut fks: BTreeMap<i64, (String, Vec<(String, String)>)> = BTreeMap::new();
    for row in rows {
        let (id, parent, from, to) = row.unwrap();
        fks.entry(id)
            .or_insert_with(|| (parent, Vec::new()))
            .1
            .push((from, to));
    }
    fks.into_values().collect()
}

/// Column name → primary-key position (0 = not in the key).
fn columns(c: &Connection, table: &str) -> BTreeMap<String, i64> {
    let mut stmt = c
        .prepare("SELECT name, pk FROM pragma_table_info(?1)")
        .unwrap();
    stmt.query_map([table], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn every_table_is_strict() {
    let (_dir, w) = common::writer();
    for table in common::tables(&w) {
        if SEARCH_INDEX.contains(&table.as_str()) {
            continue;
        }
        let strict: i64 = w
            .conn()
            .query_row(
                "SELECT strict FROM pragma_table_list WHERE schema = 'main' AND name = ?1",
                [&table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(strict, 1, "{table} is not STRICT");
        let sql: String = w
            .conn()
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = ?1",
                [&table],
                |r| r.get(0),
            )
            .unwrap();
        assert!(sql.trim_end().ends_with("STRICT"), "{table}: {sql}");
    }
}

#[test]
fn every_community_owned_table_keys_or_references_community_id() {
    let (_dir, w) = common::writer();
    let mut without = BTreeSet::new();
    for table in common::tables(&w) {
        if SEARCH_INDEX.contains(&table.as_str()) {
            continue;
        }
        let cols = columns(w.conn(), &table);
        let Some(&pk) = cols.get("community_id") else {
            without.insert(table);
            continue;
        };
        let in_fk = foreign_keys(w.conn(), &table)
            .iter()
            .any(|(_, pairs)| pairs.iter().any(|(from, _)| from == "community_id"));
        assert!(
            pk > 0 || in_fk,
            "{table}: community_id in neither the key nor a foreign key"
        );
    }
    assert_eq!(without, HOST_WIDE.iter().map(|t| (*t).to_owned()).collect());
}

#[test]
fn foreign_keys_between_community_tables_include_community_id() {
    let (_dir, w) = common::writer();
    for table in common::tables(&w) {
        if !columns(w.conn(), &table).contains_key("community_id") {
            continue;
        }
        for (parent, pairs) in foreign_keys(w.conn(), &table) {
            let parent_owned = columns(w.conn(), &parent).contains_key("community_id");
            let composite = pairs.contains(&("community_id".into(), "community_id".into()));
            let known = NON_COMPOSITE_EXCEPTIONS.contains(&(table.as_str(), parent.as_str()));
            assert!(
                !parent_owned || composite || known,
                "{table} -> {parent} {pairs:?} does not include community_id"
            );
            assert!(
                !(composite && known),
                "{table} -> {parent} is fixed; drop the exception"
            );
        }
    }
}

/// Rows of `PRAGMA foreign_key_check`, or its "foreign key mismatch" error.
fn fk_check(c: &Connection) -> rusqlite::Result<usize> {
    let mut stmt = c.prepare("PRAGMA foreign_key_check")?;
    let rows = stmt.query_map([], |_| Ok(()))?;
    rows.collect::<rusqlite::Result<Vec<()>>>().map(|v| v.len())
}

#[test]
fn every_foreign_key_resolves_to_a_unique_parent_key() {
    // `foreign_key_check` raises "foreign key mismatch" for a parent without a unique index;
    // SQLite otherwise reports that only at the first write to the child.
    let (_dir, w) = common::writer();
    assert_eq!(fk_check(w.conn()).unwrap(), 0);

    // Negative control: the check does detect a parent column without a unique index.
    let bad = Connection::open_in_memory().unwrap();
    bad.execute_batch(
        "CREATE TABLE p (x INTEGER) STRICT; \
         CREATE TABLE c (y INTEGER REFERENCES p (x)) STRICT;",
    )
    .unwrap();
    let err = fk_check(&bad).unwrap_err();
    assert!(err.to_string().contains("foreign key mismatch"), "{err}");
}

/// Whether some index of `table` starts with `columns` (in any order).
fn indexed(c: &Connection, table: &str, columns: &[&str]) -> bool {
    let mut stmt = c.prepare("SELECT name FROM pragma_index_list(?1)").unwrap();
    let names: Vec<String> = stmt
        .query_map([table], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let want: BTreeSet<&str> = columns.iter().copied().collect();
    names.iter().any(|name| {
        let mut stmt = c
            .prepare("SELECT name FROM pragma_index_info(?1) ORDER BY seqno")
            .unwrap();
        let cols: Vec<String> = stmt
            .query_map([name], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        cols.len() >= columns.len()
            && cols[..columns.len()]
                .iter()
                .map(String::as_str)
                .collect::<BTreeSet<_>>()
                == want
    })
}

#[test]
fn foreign_keys_to_members_and_channels_have_child_indexes() {
    // Deleting a member or a channel looks up every child row through these columns: without
    // an index, each lookup scans the whole child table (migration 0015).
    let (_dir, w) = common::writer();
    let children: [(&str, &[&str]); 9] = [
        ("messages", &["community_id", "author_member_id"]),
        ("reactions", &["community_id", "member_id"]),
        ("audit_log", &["community_id", "actor_member_id"]),
        ("attachments", &["community_id", "uploader_id"]),
        ("attachments", &["community_id", "channel_id"]),
        ("member_channel_floor", &["community_id", "channel_id"]),
        ("invites", &["community_id", "created_by"]),
        ("slowmode_state", &["community_id", "member_id"]),
        ("reports", &["community_id", "target_member_id"]),
    ];
    let missing: Vec<_> = children
        .iter()
        .filter(|(t, cols)| !indexed(w.conn(), t, cols))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}
