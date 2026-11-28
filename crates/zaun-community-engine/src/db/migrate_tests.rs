use super::*;

fn conn() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap()
        == 1
}

#[test]
fn versions_are_contiguous_from_one() {
    for (i, m) in MIGRATIONS.iter().enumerate() {
        assert_eq!(m.version as usize, i + 1, "{}", m.name);
        assert!(m.name.starts_with(&format!("{:04}_", m.version)));
    }
    assert_eq!(SCHEMA_VERSION as usize, MIGRATIONS.len());
}

#[test]
fn a_failing_migration_rolls_back_every_pending_one() {
    let migrations = [
        Migration {
            version: 1,
            name: "0001_ok",
            sql: "CREATE TABLE a (x INTEGER) STRICT;",
        },
        Migration {
            version: 2,
            name: "0002_bad",
            sql: "CREATE TABLE b (x INTEGER) STRICT; NOT SQL;",
        },
    ];
    let mut conn = conn();
    let err = apply(&mut conn, &migrations).unwrap_err();
    assert!(
        matches!(err, DbError::Migration { version: 2, .. }),
        "{err:?}"
    );
    assert_eq!(user_version(&conn).unwrap(), 0);
    assert!(!table_exists(&conn, "a"));
    assert!(!table_exists(&conn, "b"));
}

#[test]
fn only_pending_migrations_run() {
    let mut conn = conn();
    assert_eq!(apply(&mut conn, &MIGRATIONS[..1]).unwrap(), 1);
    let second = Migration {
        version: 2,
        name: "0002_next",
        sql: "CREATE TABLE extra (x INTEGER) STRICT;",
    };
    let all = [MIGRATIONS[0], second];
    assert_eq!(apply(&mut conn, &all).unwrap(), 2);
    assert_eq!(user_version(&conn).unwrap(), 2);
    assert!(table_exists(&conn, "extra"));
    // Running again is a no-op (0001 would fail on `CREATE TABLE` if it re-ran).
    assert_eq!(apply(&mut conn, &all).unwrap(), 2);
    let err = apply(&mut conn, &MIGRATIONS[..1]).unwrap_err();
    assert!(
        matches!(
            err,
            DbError::SchemaTooNew {
                found: 2,
                supported: 1
            }
        ),
        "{err:?}"
    );
}

#[test]
fn negative_user_version_is_refused() {
    assert!(check_supported(-1, 5).is_err());
    assert!(check_supported(0, 5).is_ok());
    assert!(check_supported(5, 5).is_ok());
    assert!(check_supported(6, 5).is_err());
}
