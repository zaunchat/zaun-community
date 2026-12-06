//! The host database's incarnation (`host_meta` key `incarnation`, 16 random bytes,
//! specification §6.3): made on first open, made again after `zaun-host restore` and
//! `zaun-host import`, sent in every welcome. A restored database numbers its streams again
//! from where the backup left them; a client that sees another incarnation drops its cursors
//! instead of skipping the events it believes it has.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use zaun_community_protocol::ids::Incarnation;

use crate::db::{DbError, Writer};

/// The `host_meta` key.
pub const KEY: &str = "incarnation";

/// The stored incarnation, made and stored when there is none.
///
/// # Errors
/// SQLite errors, a stored value that is not 16 bytes, or a failed random source.
pub fn load_or_create(conn: &Connection) -> Result<Incarnation, DbError> {
    let stored: Option<Vec<u8>> = conn
        .query_row("SELECT v FROM host_meta WHERE k = ?1", [KEY], |r| r.get(0))
        .optional()?;
    match stored {
        Some(v) => {
            let bytes: [u8; 16] = v.as_slice().try_into().map_err(|_| {
                DbError::Sqlite(rusqlite::Error::InvalidColumnType(
                    0,
                    KEY.into(),
                    rusqlite::types::Type::Blob,
                ))
            })?;
            Ok(Incarnation::from_bytes(bytes))
        }
        None => regenerate(conn),
    }
}

/// A new incarnation, stored in place of the old one.
///
/// # Errors
/// SQLite errors, or a failed random source.
pub fn regenerate(conn: &Connection) -> Result<Incarnation, DbError> {
    let fresh = Incarnation::random().map_err(|_| DbError::Rng)?;
    conn.execute(
        "INSERT INTO host_meta (k, v) VALUES (?1, ?2) ON CONFLICT (k) DO UPDATE SET v = ?2",
        rusqlite::params![KEY, fresh.as_bytes().as_slice()],
    )?;
    Ok(fresh)
}

/// [`regenerate`] on the database at `path`, opened (and migrated) for it alone: for
/// `zaun-host restore`, with the host stopped.
///
/// # Errors
/// As [`Writer::open`] and [`regenerate`].
pub fn regenerate_at(path: &Path) -> Result<Incarnation, DbError> {
    let mut db = Writer::open(path)?;
    db.transaction(|tx| regenerate(tx))
}
