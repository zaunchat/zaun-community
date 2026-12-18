//! Opening `host.db`: migrations, settings, idempotent re-open, version refusal, file mode.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use rusqlite::Connection;
use zaun_community_engine::db::{DbError, MIGRATIONS, SCHEMA_VERSION, Writer};
use zaun_community_engine::repo::communities;

#[test]
fn migrations_apply_on_a_fresh_database() {
    let (_dir, w) = common::writer();
    assert_eq!(w.schema_version().unwrap(), i64::from(SCHEMA_VERSION));
    assert_eq!(SCHEMA_VERSION, 36);
    let tables = common::tables(&w);
    assert_eq!(tables.len(), 77, "{tables:?}");
    assert_eq!(tables.first().map(String::as_str), Some("host_meta"));
    // 0002 recreates `attachments` and adds its trash and download slots; 0003 adds the voice
    // participants and moderation tables, 0004 the delegation history; 0005 adds a column;
    // 0006 the bot tables; 0007 and 0009 add columns; 0008 direct messages;
    // 0010 custom member status; 0011 changes data only; 0012 bot settings; 0013 and 0014
    // add a column; 0015, 0016 and 0017 add columns and indexes; 0018 adds one and rebuilds bot settings;
    // 0019 rebuilds `audit_log`; 0020 and 0021 add columns and indexes; 0022 adds columns;
    // 0023 rebuilds `attachments`; 0024 adds the expression tables and rebuilds `audit_log`
    // again; 0025 adds the search map and the FTS5 index with its shadow tables; 0026 rebuilds
    // `expressions`; 0027 adds the pins; 0028 the avatars and their uploads; 0029 changes
    // data only; 0030 adds the AutoMod tables and rebuilds `audit_log` once more; 0031 adds
    // the command permissions and 0032 the bot logs; 0033 rebuilds `audit_log`; 0034 adds
    // bios, banners, community pictures and their uploads; 0035 the encrypted channels'
    // tables and two message columns; 0036 the direct-message requests and block lists.
    assert_eq!(
        &tables[tables.len() - 44..tables.len() - 27],
        [
            "attachment_trash",
            "attachment_sends",
            "voice_participants",
            "voice_moderation",
            "community_delegation_history",
            "bot_packages",
            "bots",
            "app_commands",
            "interactions",
            "dm_channels",
            "member_settings",
            "member_status",
            "bot_config",
            "attachments",
            "expression_trash",
            "message_stickers",
            "expression_uploads",
        ]
    );
    assert_eq!(
        &tables[tables.len() - 27..tables.len() - 12],
        [
            "message_search",
            "message_fts",
            "message_fts_data",
            "message_fts_idx",
            "message_fts_docsize",
            "message_fts_config",
            "expressions",
            "message_pins",
            "member_avatars",
            "avatar_uploads",
            "automod_rules",
            "automod_revisions",
            "command_permissions",
            "bot_logs",
            "audit_log"
        ]
    );
    assert_eq!(
        &tables[tables.len() - 12..tables.len() - 6],
        [
            "member_bios",
            "member_banners",
            "community_pictures",
            "banner_uploads",
            "community_icon_uploads",
            "community_banner_uploads",
        ]
    );
    assert_eq!(
        &tables[tables.len() - 6..tables.len() - 2],
        [
            "e2ee_groups",
            "e2ee_group_members",
            "e2ee_trees",
            "e2ee_key_packages"
        ]
    );
    assert_eq!(&tables[tables.len() - 2..], ["dm_requests", "dm_blocks"]);
}

#[test]
fn connection_settings_match_schema_md() {
    let (_dir, w) = common::writer();
    let c = w.conn();
    let text = |p: &str| {
        c.pragma_query_value(None, p, |r| r.get::<_, String>(0))
            .unwrap()
    };
    let int = |p: &str| {
        c.pragma_query_value(None, p, |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(text("journal_mode"), "wal");
    assert_eq!(int("foreign_keys"), 1);
    assert_eq!(int("synchronous"), 1, "NORMAL");
    assert_eq!(int("secure_delete"), 1);
    assert_eq!(int("journal_size_limit"), 8 * 1024 * 1024);
    assert_eq!(int("busy_timeout"), 5_000);
}

fn schema_snapshot(w: &Writer) -> Vec<(String, String, Option<String>)> {
    let mut stmt = w
        .conn()
        .prepare("SELECT type, name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn reopen_is_a_no_op() {
    let (_dir, path) = common::temp_db();
    let id = common::community_id(1);
    let before = {
        let mut w = Writer::open(&path).unwrap();
        common::add_community(&mut w, id);
        schema_snapshot(&w)
    };
    let w = Writer::open(&path).unwrap();
    assert_eq!(w.schema_version().unwrap(), i64::from(SCHEMA_VERSION));
    assert_eq!(schema_snapshot(&w), before);
    assert!(communities::get(w.conn(), id).unwrap().is_some());
}

#[test]
fn a_newer_schema_is_refused_before_any_change() {
    let (_dir, path) = common::temp_db();
    drop(Writer::open(&path).unwrap());
    let raw = Connection::open(&path).unwrap();
    raw.pragma_update(None, "user_version", 99).unwrap();
    raw.pragma_update(None, "journal_mode", "DELETE").unwrap();
    drop(raw);

    let err = Writer::open(&path).unwrap_err();
    assert!(
        matches!(err, DbError::SchemaTooNew { found: 99, supported } if supported == SCHEMA_VERSION),
        "{err:?}"
    );
    let raw = Connection::open(&path).unwrap();
    let mode: String = raw
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(
        mode, "delete",
        "the refused open must not switch the journal mode"
    );
}

#[test]
fn migration_sql_is_schema_md_verbatim() {
    // schema.md is the normative source of migration 0001. The design documents are kept out
    // of the published repository; without them this check is skipped.
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/community-protocol/schema.md"
    );
    let Ok(doc) = std::fs::read_to_string(path) else {
        eprintln!("{path} not present; skipped");
        return;
    };
    let start = doc.find("## Migration 0001").unwrap();
    let block = &doc[start..];
    let body = &block[block.find("```sql\n").unwrap() + 7..];
    let ddl = &body[..body.find("```").unwrap()];
    assert_eq!(
        MIGRATIONS[0].sql, ddl,
        "0001_initial.sql differs from schema.md"
    );
}

#[cfg(unix)]
#[test]
fn database_and_wal_are_mode_0600() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, path) = common::temp_db();
    let mut w = Writer::open(&path).unwrap();
    common::add_community(&mut w, common::community_id(1));
    let mode = |name: &str| {
        std::fs::metadata(dir.path().join(name))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode("host.db"), 0o600);
    assert_eq!(mode("host.db-wal"), 0o600);
    assert_eq!(mode("host.db-shm"), 0o600);
}

#[cfg(unix)]
#[test]
fn an_existing_world_readable_database_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, path) = common::temp_db();
    drop(Writer::open(&path).unwrap());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let err = Writer::open(&path).unwrap_err();
    assert!(
        matches!(err, DbError::InsecureFileMode { mode: 0o644, .. }),
        "{err:?}"
    );
}
