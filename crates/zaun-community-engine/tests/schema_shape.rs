//! Structural properties of the migrated schema, read back from SQLite itself
//! (`sqlite_master`, `pragma_table_list`, `pragma_table_info`, `pragma_foreign_key_list`).
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

/// Host-wide tables with no `community_id` at all.
const HOST_WIDE: [&str; 3] = ["host_meta", "outbox", "rate_counters"];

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
