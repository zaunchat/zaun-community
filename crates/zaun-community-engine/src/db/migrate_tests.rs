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
fn migration_0029_gives_everyone_stream_unless_an_owner_took_it_away() {
    let conn = conn();
    conn.execute_batch(
        "CREATE TABLE roles (community_id BLOB, role_id BLOB, permissions INTEGER);
         CREATE TABLE audit_log (community_id BLOB, action TEXT, target_id BLOB, changes TEXT);
         CREATE TABLE voice_participants (member_id BLOB) STRICT;
         INSERT INTO voice_participants VALUES (x'01');
         INSERT INTO roles VALUES (x'01', zeroblob(16), 1), (x'02', zeroblob(16), 1),
             (x'03', zeroblob(16), 17179869185), (x'01', x'00000000000000000000000000000001', 1);
         -- Community 2's owner took STREAM off @everyone.
         INSERT INTO audit_log VALUES
             (x'02', 'role.update', zeroblob(16), '{\"permissions\":[\"17179869185\",\"1\"]}');",
    )
    .unwrap();
    let m = MIGRATIONS.iter().find(|m| m.version == 29).unwrap();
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
    assert_eq!(perms(1, true), 17_179_869_185, "added");
    assert_eq!(perms(1, false), 1, "other roles untouched");
    assert_eq!(perms(2, true), 1, "the owner's choice stays");
    assert_eq!(perms(3, true), 17_179_869_185, "already there");
    let flags: (i64, i64) = conn
        .query_row(
            "SELECT self_video, self_stream FROM voice_participants",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(flags, (0, 0), "a stay sends neither");
}

/// The tables migration 0015 reads and changes, with only the columns it touches.
const BEFORE_0016: &str = "
    CREATE TABLE member_channel_floor (community_id BLOB, member_id BLOB, channel_id BLOB,
        floor_seq INTEGER NOT NULL CHECK (floor_seq >= 1), set_at INTEGER NOT NULL) STRICT;
    CREATE TABLE messages (community_id BLOB, channel_id BLOB, created_seq INTEGER,
        policy_rev INTEGER, created_at INTEGER);
    CREATE TABLE members (community_id BLOB, member_id BLOB, state TEXT,
        joined_at INTEGER, approved_at INTEGER, probation_until INTEGER,
        invited_by_invite BLOB) STRICT;
    CREATE TABLE invites (community_id BLOB, invite_id BLOB,
        admission_overrides TEXT NOT NULL DEFAULT '{}') STRICT;";

#[test]
fn migration_0016_keeps_each_members_invitation_overrides() {
    let conn = conn();
    conn.execute_batch(BEFORE_0016).unwrap();
    conn.execute_batch(
        "INSERT INTO invites VALUES (x'01', x'0b', '{\"waiting_period_s\":600,\
             \"probation_period_s\":7200,\"probation_activity_min\":4,\
             \"newcomer_restrictions\":\"16384\"}'), (x'01', x'0c', '{}');
         -- In probation since 1000, with the policy's one hour.
         INSERT INTO members VALUES (x'01', x'01', 'probation', 1000, NULL, 3601000, x'0b');
         INSERT INTO members VALUES (x'01', x'02', 'active', 1000, NULL, NULL, x'0c');
         INSERT INTO members VALUES (x'01', x'03', 'active', 1000, NULL, NULL, NULL);",
    )
    .unwrap();
    let m = MIGRATIONS.iter().find(|m| m.version == 16).unwrap();
    conn.execute_batch(m.sql).unwrap();
    type Row = (
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    );
    let row = |member: u8| -> Row {
        conn.query_row(
            "SELECT admission_waiting_s, admission_probation_s, admission_activity_min, \
             admission_newcomer, probation_until FROM members WHERE member_id = ?1",
            [[member]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap()
    };
    assert_eq!(
        row(1),
        (Some(600), Some(7200), Some(4), Some(16384), Some(7_201_000))
    );
    assert_eq!(row(2), (None, None, None, None, None));
    assert_eq!(row(3), (None, None, None, None, None));
}

#[test]
fn migration_0016_backfills_access_from_the_head_at_access_time() {
    let conn = conn();
    conn.execute_batch(BEFORE_0016).unwrap();
    conn.execute_batch(
        "INSERT INTO messages VALUES (x'01', x'0a', 1, 1, 100), (x'01', x'0a', 2, 1, 200),
             (x'01', x'0a', 3, 2, 200), (x'01', x'0a', 4, 2, 300);
         -- Joined a `full` channel at 250: floor 1, head then 3.
         INSERT INTO member_channel_floor VALUES (x'01', x'01', x'0a', 1, 250);
         -- Its floor was raised past the head at access (a `since_joined` switch).
         INSERT INTO member_channel_floor VALUES (x'01', x'02', x'0a', 5, 150);
         -- Joined before any message.
         INSERT INTO member_channel_floor VALUES (x'01', x'03', x'0a', 1, 50);",
    )
    .unwrap();
    let m = MIGRATIONS.iter().find(|m| m.version == 16).unwrap();
    conn.execute_batch(m.sql).unwrap();
    let access = |member: u8| -> i64 {
        conn.query_row(
            "SELECT access_seq FROM member_channel_floor WHERE member_id = ?1",
            [[member]],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(access(1), 3, "the head when it joined");
    assert_eq!(access(2), 4, "never below the floor");
    assert_eq!(access(3), 0, "nothing preceded it");
}

#[test]
fn migration_0017_fills_in_each_communitys_delegation_expiry() {
    use zaun_community_protocol::crypto::{self, SecretKey};
    use zaun_community_protocol::signed::{HostDelegation, Scopes, SignedObject};

    let mut conn = conn();
    apply(&mut conn, &MIGRATIONS[..14]).unwrap();
    let host = SecretKey::generate().unwrap().public_key();
    let delegation = |expires_at| {
        HostDelegation {
            community_id: crypto::community_id(&host, &[1; 32]),
            host_id: crypto::host_id(&host),
            host_public_key: host.clone(),
            host_addresses: vec!["simplex:/contact#/?v=2&smp=test".to_owned()],
            scopes: Scopes::V1_HOST,
            epoch: 1,
            not_before: 0,
            expires_at,
            issued_at: 0,
        }
        .to_bytes()
        .unwrap()
    };
    let rows: [(u8, Vec<u8>); 4] = [
        (1, delegation(Some(1_800_000_000_000))),
        (2, delegation(None)),
        (3, delegation(Some(u64::MAX))),
        (4, b"not a delegation".to_vec()),
    ];
    for (c, bytes) in &rows {
        conn.execute(
            "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
             delegation, delegation_sig, delegation_epoch, state, created_at) \
             VALUES (?1, x'01', x'01', 1, ?2, x'01', 1, 'active', 0)",
            rusqlite::params![[*c; 32], bytes],
        )
        .unwrap();
    }
    apply(&mut conn, MIGRATIONS).unwrap();
    let expiry = |c: u8| -> Option<i64> {
        conn.query_row(
            "SELECT delegation_expires_at FROM communities WHERE community_id = ?1",
            [[c; 32]],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(expiry(1), Some(1_800_000_000_000));
    assert_eq!(expiry(2), None);
    assert_eq!(expiry(3), Some(i64::MAX));
    assert_eq!(expiry(4), Some(0), "a corrupt delegation counts as expired");
}

#[test]
fn migration_0018_keeps_bot_settings_in_the_clear_for_the_engine_to_seal() {
    let mut conn = Connection::open_in_memory().unwrap();
    apply(&mut conn, &MIGRATIONS[..14]).unwrap();
    // A 0.4.x host's row; foreign keys off, so no community or bot is needed.
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.execute(
        "INSERT INTO bot_config (community_id, bot_id, key, value, updated_at) \
         VALUES (x'01', x'02', 'token', 'abc', 5)",
        [],
    )
    .unwrap();
    apply(&mut conn, MIGRATIONS).unwrap();
    let row: (String, Option<Vec<u8>>, i64) = conn
        .query_row(
            "SELECT value, sealed, updated_at FROM bot_config",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(row, ("abc".to_owned(), None, 5));
    let both = conn.execute(
        "INSERT INTO bot_config (community_id, bot_id, key, value, sealed, updated_at) \
         VALUES (x'01', x'02', 'x', 'a', x'00', 5)",
        [],
    );
    assert!(both.is_err(), "a value is either clear or sealed");
}

#[test]
fn migration_0019_keeps_the_audit_log_and_lets_the_operators_bot_changes_have_no_actor() {
    let mut conn = Connection::open_in_memory().unwrap();
    // Audit rows without their community and members: only the table is under test.
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    let before: Vec<Migration> = MIGRATIONS
        .iter()
        .copied()
        .filter(|m| m.version < 19)
        .collect();
    apply(&mut conn, &before).unwrap();
    let insert = "INSERT INTO audit_log (seq, audit_id, community_id, actor_member_id, action, \
        target_kind, changes, created_at) VALUES (?1, ?2, x'01', ?3, ?4, 'member', '{}', 5)";
    let actor: Option<Vec<u8>> = Some(vec![7; 16]);
    conn.execute(
        insert,
        rusqlite::params![3, vec![1u8; 16], actor, "role.update"],
    )
    .unwrap();
    conn.execute(
        insert,
        rusqlite::params![9, vec![2u8; 16], None::<Vec<u8>>, "lockdown.expire"],
    )
    .unwrap();
    // Before: the operator's bot change needs an actor.
    let none: Option<Vec<u8>> = None;
    assert!(
        conn.execute(
            insert,
            rusqlite::params![10, vec![3u8; 16], none, "bot.install"]
        )
        .is_err()
    );
    apply(&mut conn, MIGRATIONS).unwrap();
    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT seq, action FROM audit_log ORDER BY seq")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        [(3, "role.update".into()), (9, "lockdown.expire".into())]
    );
    let add = "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, \
        target_kind, created_at) VALUES (?1, x'01', NULL, ?2, 'member', 6)";
    conn.execute(add, rusqlite::params![vec![4u8; 16], "bot.install"])
        .unwrap();
    assert!(
        conn.execute(add, rusqlite::params![vec![5u8; 16], "role.update"])
            .is_err()
    );
    let next: i64 = conn
        .query_row("SELECT max(seq) FROM audit_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(next, 10, "seq continues after the copied rows");
    assert!(table_exists(&conn, "audit_log"));
    assert!(!table_exists(&conn, "audit_log_next"));
}

#[test]
fn migration_0020_lists_members_by_state_from_the_index_alone() {
    let mut conn = conn();
    apply(&mut conn, MIGRATIONS).unwrap();
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_index_info('members_by_state') ORDER BY seqno")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(columns, ["community_id", "state", "member_id"]);
    let plan: String = conn
        .query_row(
            "EXPLAIN QUERY PLAN SELECT member_id FROM members \
             WHERE community_id = x'01' AND state = 'active'",
            [],
            |r| r.get(3),
        )
        .unwrap();
    assert!(plan.contains("COVERING INDEX members_by_state"), "{plan}");
}

#[test]
fn bots_from_before_0021_keep_running_and_have_no_source() {
    use zaun_community_protocol::command::object::{BotSource, SourceKind};
    use zaun_community_protocol::ids::{BotId, CommunityId, PublisherId};
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    assert_eq!(apply(&mut conn, &MIGRATIONS[..20]).unwrap(), 20);
    // A row as a 0020 host wrote it (foreign keys off: only the bots row matters here).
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
    assert_eq!(
        crate::service::bots::card_for(&row, None, false).source,
        None
    );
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
