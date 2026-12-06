//! Errors from opening and migrating the host database.

use std::path::PathBuf;

/// Why the host database could not be opened or migrated.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// Creating or inspecting the database file failed.
    #[error("database file {path}: {source}")]
    Io {
        /// The database path.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The database file is readable or writable by someone other than its owner.
    #[error("database file {path} has mode {mode:o}; it must be 600")]
    InsecureFileMode {
        /// The database path.
        path: PathBuf,
        /// The permission bits found (`mode & 0o777`).
        mode: u32,
    },
    /// The database was written by a newer binary (`PRAGMA user_version` above
    /// [`SCHEMA_VERSION`](crate::db::SCHEMA_VERSION)), or holds a version no binary writes.
    #[error(
        "database schema version {found} is not supported (this binary knows up to {supported})"
    )]
    SchemaTooNew {
        /// The `user_version` found.
        found: i64,
        /// The newest version this binary knows.
        supported: u32,
    },
    /// SQLite refused a connection setting (for example WAL mode).
    #[error("SQLite setting {pragma} is {actual}, expected {expected}")]
    Setting {
        /// The pragma name.
        pragma: &'static str,
        /// The value SQLite reported.
        actual: String,
        /// The value required by `schema.md`.
        expected: &'static str,
    },
    /// A migration's SQL failed; nothing of it (or of later migrations) was applied.
    #[error("migration {version} failed: {source}")]
    Migration {
        /// The migration's version number.
        version: u32,
        /// The SQLite error.
        #[source]
        source: rusqlite::Error,
    },
    /// Another connection kept `wal_checkpoint(TRUNCATE)` from emptying the WAL.
    #[error("another process is reading host.db, so its WAL was not emptied; try again")]
    CheckpointBusy,
    /// Any other SQLite error.
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    /// `secret.key` is not the host secret `host.db`'s secrets were sealed under: a lost
    /// or replaced file (restore it from the backup that holds this `host.db`).
    #[error("secret.key does not match host.db (restore the secret.key that belongs to it)")]
    SecretKeyMismatch,
    /// The OS random source failed.
    #[error("the random number generator failed")]
    Rng,
}
