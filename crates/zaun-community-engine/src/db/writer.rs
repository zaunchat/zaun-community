//! The single writer (ADR-0002): one connection, one `BEGIN IMMEDIATE` transaction per unit of
//! work (`schema.md`, "Transaction boundaries").

use std::path::Path;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::db::{DbError, MIGRATIONS, SCHEMA_VERSION, file, migrate};

/// `busy_timeout` in milliseconds (`schema.md`, "Connection settings").
pub const BUSY_TIMEOUT_MS: u64 = 5_000;

/// Compiled statements kept per connection.
const STATEMENT_CACHE: usize = 256;
/// The most bytes `host.db-wal` keeps after a checkpoint (8 MiB).
const JOURNAL_SIZE_LIMIT: i64 = 8 * 1024 * 1024;

/// Owns the write connection to `host.db`. `Send` but not `Sync`: it lives on the writer
/// thread, and only it mutates community state.
#[derive(Debug)]
pub struct Writer {
    conn: Connection,
}

impl Writer {
    /// Opens or creates the database at `path`, then migrates it to [`SCHEMA_VERSION`].
    ///
    /// Re-opening an up-to-date database changes nothing.
    ///
    /// # Errors
    /// - [`DbError::Io`] or [`DbError::InsecureFileMode`] for the file itself;
    /// - [`DbError::SchemaTooNew`] when a newer binary wrote it (checked before any write);
    /// - [`DbError::Setting`] when SQLite refuses WAL or foreign keys;
    /// - [`DbError::Migration`] when a migration fails (nothing is applied).
    pub fn open(path: &Path) -> Result<Self, DbError> {
        file::prepare(path)?;
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        migrate::check_supported(migrate::user_version(&conn)?, SCHEMA_VERSION)?;
        configure(&conn)?;
        // Room for every statement of the hot paths (a command, the distributor, the timers),
        // so that they stay compiled instead of evicting each other (the default keeps 16).
        conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
        migrate::apply(&mut conn, MIGRATIONS)?;
        Ok(Self { conn })
    }

    /// Installs `budget`'s progress handler on the write connection ([`crate::db::budget`]).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn watch(&mut self, budget: &crate::db::budget::Budget) -> Result<(), DbError> {
        Ok(budget.install(&mut self.conn)?)
    }

    /// Runs `f` in one `BEGIN IMMEDIATE` transaction. Commits when `f` returns `Ok`; rolls
    /// back when it returns `Err` (or panics).
    ///
    /// # Errors
    /// `f`'s error, or the SQLite error from `BEGIN` or `COMMIT` (for example a deferred
    /// foreign key violated at commit).
    pub fn transaction<T, E>(
        &mut self,
        f: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<rusqlite::Error>,
    {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    /// Runs `f` in one `BEGIN IMMEDIATE` transaction that is always rolled back: a dry run.
    ///
    /// # Errors
    /// `f`'s error, or the SQLite error from `BEGIN` or `ROLLBACK`.
    pub fn rolled_back<T, E>(
        &mut self,
        f: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<rusqlite::Error>,
    {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = f(&tx);
        tx.rollback()?;
        value
    }

    /// Registers the secrets-at-rest functions under the host secret's key
    /// ([`crate::db::secrets`]), re-seals once what the signing key's old derivation sealed
    /// ([`crate::db::secrets::rekey`]) and seals what is still in the clear (after migration
    /// 0015). When it changed anything, the WAL is checkpointed and truncated, so no page with
    /// the plaintext or the old sealing stays in `host.db-wal` (`secure_delete` already
    /// overwrites it in `host.db`).
    ///
    /// # Errors
    /// [`DbError::SecretKeyMismatch`] for another `secret.key` than the one `host.db` was
    /// sealed under; SQLite errors.
    pub fn seal_secrets(
        &mut self,
        host: &zaun_community_protocol::crypto::SecretKey,
        secret: &crate::HostSecret,
    ) -> Result<(), DbError> {
        crate::db::secrets::install(&self.conn, secret)?;
        let sealed = self.transaction(|tx| {
            let rekeyed = crate::db::secrets::rekey(tx, host, secret).map_err(|e| match e {
                crate::db::secrets::RekeyError::Mismatch => DbError::SecretKeyMismatch,
                crate::db::secrets::RekeyError::Sqlite(e) => DbError::Sqlite(e),
            })?;
            Ok::<_, DbError>(rekeyed + crate::db::secrets::seal_plaintext(tx)?)
        })?;
        if sealed > 0 {
            // Best effort: a reader (`zaun-host doctor`) may hold the WAL for a moment; the
            // frames are overwritten once the WAL restarts anyway.
            self.checkpoint()?;
        }
        Ok(())
    }

    /// `PRAGMA wal_checkpoint(TRUNCATE)`: every committed page into `host.db`, the WAL emptied
    /// (uncommitted frames a rolled-back transaction spilled into it included). `false` when
    /// another connection kept it from completing.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn checkpoint(&self) -> Result<bool, DbError> {
        let busy: i64 = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        Ok(busy == 0)
    }

    /// `VACUUM` (outside any transaction), then [`Writer::checkpoint`].
    ///
    /// # Errors
    /// SQLite errors, or [`DbError::CheckpointBusy`].
    pub fn compact(&self) -> Result<(), DbError> {
        self.conn.execute_batch("VACUUM")?;
        if self.checkpoint()? {
            Ok(())
        } else {
            Err(DbError::CheckpointBusy)
        }
    }

    /// The connection, for reads outside a transaction (and for inspection in tests).
    #[must_use]
    pub const fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Opens a read transaction (`BEGIN DEFERRED`) for many reads in a row: they see one
    /// snapshot and take the read lock once, where each statement alone would open and end
    /// its own. Only reads may run until [`Writer::end_read`], which the caller runs on every
    /// path; [`Writer::transaction`] fails while it is open.
    ///
    /// # Errors
    /// SQLite errors (a transaction is already open).
    pub fn begin_read(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch("BEGIN DEFERRED")
    }

    /// Ends the read transaction [`Writer::begin_read`] opened.
    ///
    /// # Errors
    /// SQLite errors (none is open).
    pub fn end_read(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch("COMMIT")
    }

    /// The schema version recorded in the database.
    ///
    /// # Errors
    /// An SQLite error.
    pub fn schema_version(&self) -> Result<i64, DbError> {
        Ok(migrate::user_version(&self.conn)?)
    }
}

/// Applies `schema.md`'s connection settings. Must run outside a transaction.
fn configure(conn: &Connection) -> Result<(), DbError> {
    let mode: String =
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(DbError::Setting {
            pragma: "journal_mode",
            actual: mode,
            expected: "wal",
        });
    }
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    // Query plans never depend on bound values (the query planner stability guarantee).
    // Without it, SQLite marks a statement whose planning looked at a parameter (any join
    // with one) to be compiled again whenever that parameter is rebound, which is on every
    // execution: a cached per-member statement was re-prepared each time it ran. No query
    // here relies on a bound value for its plan (partial indexes are matched by literals).
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
    let secure: i64 =
        conn.pragma_update_and_check(None, "secure_delete", "ON", |row| row.get(0))?;
    if secure != 1 {
        return Err(DbError::Setting {
            pragma: "secure_delete",
            actual: secure.to_string(),
            expected: "1",
        });
    }
    // Deleted text must not linger in `host.db-wal`: a checkpoint shrinks the file back to
    // this size, and the ticker truncates it after each retention pass (`Writer::checkpoint`).
    let limit: i64 =
        conn.pragma_update_and_check(None, "journal_size_limit", JOURNAL_SIZE_LIMIT, |row| {
            row.get(0)
        })?;
    if limit != JOURNAL_SIZE_LIMIT {
        return Err(DbError::Setting {
            pragma: "journal_size_limit",
            actual: limit.to_string(),
            expected: "8388608",
        });
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    let fk: i64 = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    if fk != 1 {
        return Err(DbError::Setting {
            pragma: "foreign_keys",
            actual: fk.to_string(),
            expected: "1",
        });
    }
    Ok(())
}
