//! A bot's key-value storage: its own SQLite file, never the engine's database (ADR-0019 §2).
//! The quota counts key and value bytes.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

/// Longest key, bytes.
pub const KEY_MAX: usize = 1_024;
/// Most keys one `list_keys` returns.
pub const LIST_MAX: u32 = 1_000;

/// A storage failure.
#[derive(Debug, thiserror::Error)]
pub enum KvError {
    /// The write would exceed the quota.
    #[error("storage quota exceeded")]
    QuotaExceeded,
    /// An empty or over-long key.
    #[error("invalid key")]
    InvalidKey,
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
}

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
        let n: i64 = conn.query_row(
            "SELECT COALESCE(SUM(length(CAST(key AS BLOB)) + length(value)), 0) FROM kv",
            [],
            |r| r.get(0),
        )?;
        Ok(Self {
            conn,
            quota,
            used: u64::try_from(n).unwrap_or(0),
        })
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
        Ok(self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Stores `value` under `key` if the quota allows.
    ///
    /// # Errors
    /// [`KvError::QuotaExceeded`], invalid key, SQLite failures.
    pub fn set(&mut self, key: &str, value: &[u8]) -> Result<(), KvError> {
        key_ok(key)?;
        let freed = Self::entry_size(&self.conn, key)?.unwrap_or(0);
        let after = self
            .used
            .saturating_sub(freed)
            .saturating_add(size(key, value));
        if after > self.quota {
            return Err(KvError::QuotaExceeded);
        }
        self.conn.execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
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
        let mut stmt = self.conn.prepare(
            "SELECT key FROM kv WHERE substr(key, 1, length(?1)) = ?1 AND key > ?2
             ORDER BY key LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![prefix, after.unwrap_or(""), limit.min(LIST_MAX)],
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
}
