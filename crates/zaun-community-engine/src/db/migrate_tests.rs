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

#[test]
fn migration_0011_gives_everyone_bot_commands_unless_an_owner_took_them_away() {
    let conn = conn();
    conn.execute_batch(
        "CREATE TABLE roles (community_id BLOB, role_id BLOB, permissions INTEGER);
         CREATE TABLE audit_log (community_id BLOB, action TEXT, target_id BLOB, changes TEXT);
         INSERT INTO roles VALUES (x'01', zeroblob(16), 1), (x'02', zeroblob(16), 1),
             (x'03', zeroblob(16), 134217729), (x'01', x'00000000000000000000000000000001', 1);
         -- Community 2's owner removed the bit from @everyone after 0.3.0 added it.
         INSERT INTO audit_log VALUES
             (x'02', 'role.update', zeroblob(16), '{\"permissions\":[\"134217729\",\"1\"]}'),
             (x'01', 'role.update', zeroblob(16), '{\"name\":[\"a\",\"b\"]}');",
    )
    .unwrap();
    let m = MIGRATIONS.iter().find(|m| m.version == 11).unwrap();
    conn.execute_batch(m.sql).unwrap();
    let perms = |c: u8, everyone: bool| -> i64 {
        let role = if everyone {
            [0u8; 16]
        } else {
            1u128.to_be_bytes()
        };
        conn.query_row(
            "SELECT permissions FROM roles WHERE community_id = ?1 AND role_id = ?2",
            rusqlite::params![[c], role],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(perms(1, true), 134_217_729, "added");
    assert_eq!(perms(1, false), 1, "other roles untouched");
    assert_eq!(perms(2, true), 1, "the owner's choice stays");
    assert_eq!(perms(3, true), 134_217_729, "already there");
}

#[test]
fn bots_from_before_0015_keep_running_and_have_no_source() {
    use zaun_community_protocol::command::object::{BotSource, SourceKind};
    use zaun_community_protocol::ids::{BotId, CommunityId, PublisherId};
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    assert_eq!(apply(&mut conn, &MIGRATIONS[..14]).unwrap(), 14);
    // A row as a 0014 host wrote it (foreign keys off: only the bots row matters here).
    let (c, b) = ([1u8; 32], [2u8; 16]);
    conn.execute(
        "INSERT INTO bots (community_id, bot_id, member_id, kind, app_id, name, version, \
         signed, package_sha3, grants, state, installed_at, updated_at, granted_at) \
         VALUES (?1, ?2, ?3, 'hosted', 'org.example.old', 'Old', '1.0.0', 1, ?4, \
         '{\"permissions\":\"0\",\"capabilities\":{}}', 'enabled', 1, 1, 1)",
        rusqlite::params![
            c.as_slice(),
            b.as_slice(),
            [3u8; 16].as_slice(),
            [4u8; 32].as_slice()
        ],
    )
    .unwrap();
    assert_eq!(apply(&mut conn, MIGRATIONS).unwrap(), SCHEMA_VERSION);
    let community = CommunityId::from_slice(&c).unwrap();
    let bot = BotId::from_slice(&b).unwrap();
    let mut row = crate::repo::bots::get(&conn, community, bot)
        .unwrap()
        .unwrap();
    assert_eq!(
        (row.source.clone(), row.pending_source.clone()),
        (None, None)
    );
    assert_eq!(crate::service::bot::card_for(&row, false).source, None);
    // The new columns store what the host decided, and read back the same.
    row.source = Some(BotSource {
        kind: SourceKind::Community,
        registry_id: Some(PublisherId::from_slice(&[9; 32]).unwrap()),
        registry_name: Some("community".into()),
    });
    row.pending_source = Some(BotSource::direct());
    crate::repo::bots::save(&conn, community, &row).unwrap();
    let back = crate::repo::bots::get(&conn, community, bot)
        .unwrap()
        .unwrap();
    assert_eq!(back, row);
    // A kind this build does not know reads as direct.
    conn.execute("UPDATE bots SET source_kind = 'galactic'", [])
        .unwrap();
    let odd = crate::repo::bots::get(&conn, community, bot)
        .unwrap()
        .unwrap();
    assert_eq!(odd.source.map(|s| s.kind), Some(SourceKind::Direct));
}
