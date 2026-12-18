//! Numbered migrations recorded in `PRAGMA user_version` (ADR-0008, `schema.md`).

use rusqlite::{Connection, TransactionBehavior};

use crate::db::DbError;
use crate::db::backfill::BACKFILLS;

/// One schema migration. `version` is the `user_version` after it is applied.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// The `user_version` this migration produces; versions are 1, 2, 3, … in order.
    pub version: u32,
    /// The file name, without extension.
    pub name: &'static str,
    /// The SQL, embedded at build time.
    pub sql: &'static str,
}

/// Every migration this binary knows, in order.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "0001_initial",
        sql: include_str!("../../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "0002_attachments",
        sql: include_str!("../../migrations/0002_attachments.sql"),
    },
    Migration {
        version: 3,
        name: "0003_voice",
        sql: include_str!("../../migrations/0003_voice.sql"),
    },
    Migration {
        version: 4,
        name: "0004_delegation_history",
        sql: include_str!("../../migrations/0004_delegation_history.sql"),
    },
    Migration {
        version: 5,
        name: "0005_embeds",
        sql: include_str!("../../migrations/0005_embeds.sql"),
    },
    Migration {
        version: 6,
        name: "0006_bots",
        sql: include_str!("../../migrations/0006_bots.sql"),
    },
    Migration {
        version: 7,
        name: "0007_bot_voice",
        sql: include_str!("../../migrations/0007_bot_voice.sql"),
    },
    Migration {
        version: 8,
        name: "0008_dms",
        sql: include_str!("../../migrations/0008_dms.sql"),
    },
    Migration {
        version: 9,
        name: "0009_typing_privacy",
        sql: include_str!("../../migrations/0009_typing_privacy.sql"),
    },
    Migration {
        version: 10,
        name: "0010_member_status",
        sql: include_str!("../../migrations/0010_member_status.sql"),
    },
    Migration {
        version: 11,
        name: "0011_app_commands_bit",
        sql: include_str!("../../migrations/0011_app_commands_bit.sql"),
    },
    Migration {
        version: 12,
        name: "0012_bot_config",
        sql: include_str!("../../migrations/0012_bot_config.sql"),
    },
    Migration {
        version: 13,
        name: "0013_message_mentions",
        sql: include_str!("../../migrations/0013_message_mentions.sql"),
    },
    Migration {
        version: 14,
        name: "0014_connection_removed",
        sql: include_str!("../../migrations/0014_connection_removed.sql"),
    },
    Migration {
        version: 15,
        name: "0015_storage_privacy",
        sql: include_str!("../../migrations/0015_storage_privacy.sql"),
    },
    Migration {
        version: 16,
        name: "0016_access_control",
        sql: include_str!("../../migrations/0016_access_control.sql"),
    },
    Migration {
        version: 17,
        name: "0017_delegation_expiry",
        sql: include_str!("../../migrations/0017_delegation_expiry.sql"),
    },
    Migration {
        version: 18,
        name: "0018_secrets_at_rest",
        sql: include_str!("../../migrations/0018_secrets_at_rest.sql"),
    },
    Migration {
        version: 19,
        name: "0019_bot_operator_audit",
        sql: include_str!("../../migrations/0019_bot_operator_audit.sql"),
    },
    Migration {
        version: 20,
        name: "0020_member_state_index",
        sql: include_str!("../../migrations/0020_member_state_index.sql"),
    },
    Migration {
        version: 21,
        name: "0021_governance",
        sql: include_str!("../../migrations/0021_governance.sql"),
    },
    Migration {
        version: 22,
        name: "0022_bot_source",
        sql: include_str!("../../migrations/0022_bot_source.sql"),
    },
    Migration {
        version: 23,
        name: "0023_relay_files",
        sql: include_str!("../../migrations/0023_relay_files.sql"),
    },
    Migration {
        version: 24,
        name: "0024_expressions",
        sql: include_str!("../../migrations/0024_expressions.sql"),
    },
    Migration {
        version: 25,
        name: "0025_search",
        sql: include_str!("../../migrations/0025_search.sql"),
    },
    Migration {
        version: 26,
        name: "0026_sticker_tag_optional",
        sql: include_str!("../../migrations/0026_sticker_tag_optional.sql"),
    },
    Migration {
        version: 27,
        name: "0027_pins",
        sql: include_str!("../../migrations/0027_pins.sql"),
    },
    Migration {
        version: 28,
        name: "0028_avatars",
        sql: include_str!("../../migrations/0028_avatars.sql"),
    },
    Migration {
        version: 29,
        name: "0029_voice_video",
        sql: include_str!("../../migrations/0029_voice_video.sql"),
    },
    Migration {
        version: 30,
        name: "0030_automod",
        sql: include_str!("../../migrations/0030_automod.sql"),
    },
    Migration {
        version: 31,
        name: "0031_command_permissions",
        sql: include_str!("../../migrations/0031_command_permissions.sql"),
    },
    Migration {
        version: 32,
        name: "0032_bot_logs",
        sql: include_str!("../../migrations/0032_bot_logs.sql"),
    },
    Migration {
        version: 33,
        name: "0033_ratelimit_audit",
        sql: include_str!("../../migrations/0033_ratelimit_audit.sql"),
    },
    Migration {
        version: 34,
        name: "0034_profiles",
        sql: include_str!("../../migrations/0034_profiles.sql"),
    },
    Migration {
        version: 35,
        name: "0035_e2ee",
        sql: include_str!("../../migrations/0035_e2ee.sql"),
    },
    Migration {
        version: 36,
        name: "0036_dm_requests",
        sql: include_str!("../../migrations/0036_dm_requests.sql"),
    },
];

/// The newest schema version this binary knows.
pub const SCHEMA_VERSION: u32 = MIGRATIONS[MIGRATIONS.len() - 1].version;

/// Reads `PRAGMA user_version`.
pub(super) fn user_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// Refuses a version above `supported` (or a negative one, which no binary writes).
pub(super) fn check_supported(found: i64, supported: u32) -> Result<(), DbError> {
    if (0..=i64::from(supported)).contains(&found) {
        Ok(())
    } else {
        Err(DbError::SchemaTooNew { found, supported })
    }
}

/// Applies every migration above the current `user_version` in one `BEGIN IMMEDIATE`
/// transaction, each followed by its backfill if it has one, so either all of them apply or
/// none does. Returns the resulting version.
pub(super) fn apply(conn: &mut Connection, migrations: &[Migration]) -> Result<u32, DbError> {
    let supported = migrations.last().map_or(0, |m| m.version);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Re-read inside the write lock: another process may have migrated meanwhile.
    let current = user_version(&tx)?;
    check_supported(current, supported)?;
    for m in migrations.iter().filter(|m| i64::from(m.version) > current) {
        let failed = |source| DbError::Migration {
            version: m.version,
            source,
        };
        tx.execute_batch(m.sql).map_err(failed)?;
        for (_, backfill) in BACKFILLS.iter().filter(|(v, _)| *v == m.version) {
            backfill(&tx).map_err(failed)?;
        }
        tx.pragma_update(None, "user_version", m.version)?;
    }
    tx.commit()?;
    Ok(supported)
}

#[cfg(test)]
#[path = "migrate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "migrate_0024_tests.rs"]
mod migrate_0024_tests;

#[cfg(test)]
#[path = "migrate_0030_tests.rs"]
mod migrate_0030_tests;
