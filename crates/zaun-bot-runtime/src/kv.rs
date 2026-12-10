//! A bot's key-value storage: its own SQLite file, never the engine's database (ADR-0019 §2).
//! The quota counts key and value bytes. From zaun:bot 1.1.0 a key may expire
//! (`set-expiring`): reads skip it at once, and a sweep at most once a minute, on the bot's
//! next storage call, frees its bytes.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};

/// Longest key, bytes.
pub const KEY_MAX: usize = 1_024;
/// Most keys one `list_keys` returns.
pub const LIST_MAX: u32 = 1_000;
/// Longest time to live, ms (365 days).
pub const TTL_MAX_MS: u64 = 365 * 24 * 3_600 * 1_000;
/// How often expired keys are swept at most.
const SWEEP_EVERY: Duration = Duration::from_secs(60);

/// A storage failure.
#[derive(Debug, thiserror::Error)]
pub enum KvError {
    /// The write would exceed the quota.
    #[error("storage quota exceeded")]
    QuotaExceeded,
    /// An empty or over-long key.
    #[error("invalid key")]
    InvalidKey,
    /// `increment` on a value that is not a decimal `i64`, or a sum that overflows; a time to
    /// live of 0 or past [`TTL_MAX_MS`].
    #[error("invalid value")]
    InvalidValue,
    /// SQLite failed.
    #[error("storage failure: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The store's file could not be created.
    #[error("storage file: {0}")]
    File(std::io::Error),
}

/// One bot's store.
#[derive(Debug)]
pub struct Kv {
    conn: Connection,
    quota: u64,
    /// Key and value bytes stored, kept as writes happen (summed once at open).
    used: u64,
    /// When expired keys were last swept.
    swept: Option<Instant>,
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> i64 {
    i64::try_from(crate::clock::epoch_ms()).unwrap_or(i64::MAX)
}

/// A live value and its expiry (ms since the epoch), if any.
type Entry = (Vec<u8>, Option<i64>);

/// The live-row condition, with the current time as `?9`.
const LIVE: &str = "(expires_at IS NULL OR expires_at > ?9)";

/// Creates `path` readable by the host's user only (or narrows an existing file): SQLite
/// gives its `-wal` and `-shm` files the database file's mode.
fn private_file(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

fn key_ok(key: &str) -> Result<(), KvError> {
    if key.is_empty() || key.len() > KEY_MAX {
        Err(KvError::InvalidKey)
    } else {
        Ok(())
    }
}

fn size(key: &str, value: &[u8]) -> u64 {
    u64::try_from(key.len() + value.len()).unwrap_or(u64::MAX)
}

impl Kv {
    /// Opens (creating, mode 0600) the store at `path` with a quota in bytes.
    ///
    /// # Errors
    /// SQLite and file failures.
    pub fn open(path: &Path, quota: u64) -> Result<Self, KvError> {
        private_file(path).map_err(KvError::File)?;
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value BLOB NOT NULL) STRICT;",
        )?;
        // Stores made before 1.1.0 have no expiry column.
        let has_expiry: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('kv') WHERE name = 'expires_at'",
            [],
            |r| r.get(0),
        )?;
        if !has_expiry {
            conn.execute_batch("ALTER TABLE kv ADD COLUMN expires_at INTEGER;")?;
        }
        let n: i64 = conn.query_row(
            "SELECT COALESCE(SUM(length(CAST(key AS BLOB)) + length(value)), 0) FROM kv",
            [],
            |r| r.get(0),
        )?;
        let mut kv = Self {
            conn,
            quota,
            used: u64::try_from(n).unwrap_or(0),
            swept: None,
        };
        kv.sweep()?;
        Ok(kv)
    }

    /// Deletes expired keys, freeing their bytes, at most once per [`SWEEP_EVERY`].
    fn sweep(&mut self) -> Result<(), KvError> {
        let now = crate::clock::now();
        if self
            .swept
            .is_some_and(|t| now.duration_since(t) < SWEEP_EVERY)
        {
            return Ok(());
        }
        self.swept = Some(now);
        let freed: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(length(CAST(key AS BLOB)) + length(value)), 0) FROM kv
             WHERE expires_at IS NOT NULL AND expires_at <= ?1",
            params![now_ms()],
            |r| r.get(0),
        )?;
        if freed > 0 {
            self.conn.execute(
                "DELETE FROM kv WHERE expires_at IS NOT NULL AND expires_at <= ?1",
                params![now_ms()],
            )?;
            self.used = self.used.saturating_sub(u64::try_from(freed).unwrap_or(0));
        }
        Ok(())
    }

    /// Bytes in use.
    ///
    /// # Errors
    /// None today; kept for callers that handle storage failures.
    pub fn used(&self) -> Result<u64, KvError> {
        Ok(self.used)
    }

    /// The stored size of `key`'s entry, if any.
    fn entry_size(conn: &Connection, key: &str) -> Result<Option<u64>, KvError> {
        let n: Option<i64> = conn
            .query_row(
                "SELECT length(CAST(key AS BLOB)) + length(value) FROM kv WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(n.map(|n| u64::try_from(n).unwrap_or(0)))
    }

    /// The value of `key`.
    ///
    /// # Errors
    /// Invalid key, SQLite failures.
    pub fn get(&self, key: &str) -> Result<Option<Vec<u8>>, KvError> {
        key_ok(key)?;
        Ok(self.live(key)?.map(|(v, _)| v))
    }

    /// `key`'s value and expiry, unless it has expired.
    fn live(&self, key: &str) -> Result<Option<Entry>, KvError> {
        let sql = format!("SELECT value, expires_at FROM kv WHERE key = ?1 AND {LIVE}");
        let sql = sql.replace("?9", "?2");
        Ok(self
            .conn
            .query_row(&sql, params![key, now_ms()], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    /// Stores `value` under `key` if the quota allows.
    ///
    /// # Errors
    /// [`KvError::QuotaExceeded`], invalid key, SQLite failures.
    pub fn set(&mut self, key: &str, value: &[u8]) -> Result<(), KvError> {
        self.write(key, value, None)
    }

    /// Stores `value` under `key` until `ttl_ms` from now (1 ms to [`TTL_MAX_MS`]).
    ///
    /// # Errors
    /// [`KvError::InvalidValue`] for the time to live, else as [`Kv::set`].
    pub fn set_expiring(&mut self, key: &str, value: &[u8], ttl_ms: u64) -> Result<(), KvError> {
        if ttl_ms == 0 || ttl_ms > TTL_MAX_MS {
            return Err(KvError::InvalidValue);
        }
        let at = now_ms().saturating_add(i64::try_from(ttl_ms).unwrap_or(i64::MAX));
        self.write(key, value, Some(at))
    }

    /// Adds `by` to the decimal `i64` at `key` (absent or expired: 0), keeping its expiry,
    /// and returns the sum.
    ///
    /// # Errors
    /// [`KvError::InvalidValue`] for a value that is not one or an overflow, else as
    /// [`Kv::set`].
    pub fn increment(&mut self, key: &str, by: i64) -> Result<i64, KvError> {
        key_ok(key)?;
        let (old, expires) = match self.live(key)? {
            Some((v, at)) => {
                let text = std::str::from_utf8(&v).map_err(|_| KvError::InvalidValue)?;
                (
                    text.trim()
                        .parse::<i64>()
                        .map_err(|_| KvError::InvalidValue)?,
                    at,
                )
            }
            None => (0, None),
        };
        let sum = old.checked_add(by).ok_or(KvError::InvalidValue)?;
        self.write(key, sum.to_string().as_bytes(), expires)?;
        Ok(sum)
    }

    /// Sets `key` to `new` (`None`: deletes it) when its live value is `expected` (`None`:
    /// absent). Returns whether it did.
    ///
    /// # Errors
    /// As [`Kv::set`].
    pub fn compare_and_set(
        &mut self,
        key: &str,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
    ) -> Result<bool, KvError> {
        key_ok(key)?;
        let now = self.live(key)?.map(|(v, _)| v);
        if now.as_deref() != expected {
            return Ok(false);
        }
        match new {
            Some(v) => self.write(key, v, None)?,
            None => self.delete(key)?,
        }
        Ok(true)
    }

    fn write(&mut self, key: &str, value: &[u8], expires_at: Option<i64>) -> Result<(), KvError> {
        key_ok(key)?;
        self.sweep()?;
        let freed = Self::entry_size(&self.conn, key)?.unwrap_or(0);
        let after = self
            .used
            .saturating_sub(freed)
            .saturating_add(size(key, value));
        if after > self.quota {
            return Err(KvError::QuotaExceeded);
        }
        self.conn.execute(
            "INSERT INTO kv (key, value, expires_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, expires_at = excluded.expires_at",
            params![key, value, expires_at],
        )?;
        self.used = after;
        Ok(())
    }

    /// Removes `key` (absent is fine).
    ///
    /// # Errors
    /// Invalid key, SQLite failures.
    pub fn delete(&mut self, key: &str) -> Result<(), KvError> {
        key_ok(key)?;
        let freed = Self::entry_size(&self.conn, key)?.unwrap_or(0);
        self.conn
            .execute("DELETE FROM kv WHERE key = ?1", params![key])?;
        self.used = self.used.saturating_sub(freed);
        Ok(())
    }

    /// Keys starting with `prefix`, in order, after `after`, at most `limit` (≤ 1 000).
    ///
    /// # Errors
    /// SQLite failures.
    pub fn list_keys(
        &self,
        prefix: &str,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<String>, KvError> {
        let sql = format!(
            "SELECT key FROM kv WHERE substr(key, 1, length(?1)) = ?1 AND key > ?2
             AND {} ORDER BY key LIMIT ?3",
            LIVE.replace("?9", "?4")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![prefix, after.unwrap_or(""), limit.min(LIST_MAX), now_ms()],
            |r| r.get(0),
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_counts_keys_and_values_and_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let mut kv = Kv::open(&dir.path().join("kv.db"), 10).unwrap();
        kv.set("ab", b"12345678").unwrap();
        assert_eq!(kv.used().unwrap(), 10);
        assert!(matches!(kv.set("c", b""), Err(KvError::QuotaExceeded)));
        kv.set("ab", b"1234").unwrap();
        kv.set("c", b"123").unwrap();
        assert_eq!(kv.used().unwrap(), 10);
        assert!(matches!(
            kv.set("ab", b"12345"),
            Err(KvError::QuotaExceeded)
        ));
        kv.delete("c").unwrap();
        kv.set("ab", b"12345678").unwrap();
        assert_eq!(kv.get("ab").unwrap().as_deref(), Some(&b"12345678"[..]));
        assert_eq!(kv.get("zz").unwrap(), None);
    }

    #[test]
    fn the_store_is_private_and_its_total_survives_a_reopen() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kv.db");
        let mut kv = Kv::open(&path, 100).unwrap();
        kv.set("key", b"value").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        drop(kv);
        // An older store with a wider mode is narrowed when opened.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut kv = Kv::open(&path, 100).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(kv.used().unwrap(), 8);
        kv.delete("key").unwrap();
        kv.delete("key").unwrap();
        assert_eq!(kv.used().unwrap(), 0);
    }

    #[test]
    fn list_keys_filters_by_prefix_and_pages() {
        let dir = tempfile::tempdir().unwrap();
        let mut kv = Kv::open(&dir.path().join("kv.db"), 1_000).unwrap();
        for k in ["a1", "a2", "a3", "b1", "a%"] {
            kv.set(k, b"x").unwrap();
        }
        assert_eq!(kv.list_keys("a", None, 2).unwrap(), ["a%", "a1"]);
        assert_eq!(kv.list_keys("a", Some("a1"), 10).unwrap(), ["a2", "a3"]);
        assert_eq!(kv.list_keys("", None, 10).unwrap().len(), 5);
        assert!(matches!(kv.get(""), Err(KvError::InvalidKey)));
    }

    #[test]
    fn increment_and_compare_and_set_are_one_step_each() {
        let dir = tempfile::tempdir().unwrap();
        let mut kv = Kv::open(&dir.path().join("kv.db"), 1_000).unwrap();
        assert_eq!(kv.increment("n", 5).unwrap(), 5);
        assert_eq!(kv.increment("n", -7).unwrap(), -2);
        assert_eq!(kv.get("n").unwrap().as_deref(), Some(&b"-2"[..]));
        kv.set("text", b"abc").unwrap();
        assert!(matches!(
            kv.increment("text", 1),
            Err(KvError::InvalidValue)
        ));
        kv.set("max", i64::MAX.to_string().as_bytes()).unwrap();
        assert!(matches!(kv.increment("max", 1), Err(KvError::InvalidValue)));
        assert!(kv.compare_and_set("c", None, Some(b"1")).unwrap());
        assert!(!kv.compare_and_set("c", None, Some(b"2")).unwrap());
        assert!(!kv.compare_and_set("c", Some(b"2"), Some(b"3")).unwrap());
        assert!(kv.compare_and_set("c", Some(b"1"), None).unwrap());
        assert_eq!(kv.get("c").unwrap(), None);
    }

    #[test]
    fn expired_keys_are_gone_for_reads_and_freed_by_the_sweep() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kv.db");
        let mut kv = Kv::open(&path, 1_000).unwrap();
        kv.set_expiring("short", b"v", 1).unwrap();
        kv.set_expiring("long", b"v", 60_000).unwrap();
        assert!(matches!(
            kv.set_expiring("x", b"v", 0),
            Err(KvError::InvalidValue)
        ));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(kv.get("short").unwrap(), None);
        assert_eq!(kv.list_keys("", None, 10).unwrap(), ["long"]);
        // Expired bytes count until the sweep (at open, then at most once a minute).
        assert_eq!(kv.used().unwrap(), 11);
        drop(kv);
        let mut kv = Kv::open(&path, 1_000).unwrap();
        assert_eq!(kv.used().unwrap(), 5);
        // A counter on an expired key starts again from 0, without expiry.
        assert_eq!(kv.increment("short", 2).unwrap(), 2);
        // A plain set keeps a key for good.
        kv.set("long", b"w").unwrap();
        assert_eq!(kv.list_keys("", None, 10).unwrap(), ["long", "short"]);
    }

    #[test]
    fn a_store_from_before_expiry_gains_the_column() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kv.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE kv (key TEXT PRIMARY KEY, value BLOB NOT NULL) STRICT;
             INSERT INTO kv VALUES ('k', x'01');",
        )
        .unwrap();
        drop(old);
        let kv = Kv::open(&path, 100).unwrap();
        assert_eq!(kv.get("k").unwrap().as_deref(), Some(&[1u8][..]));
    }
}
