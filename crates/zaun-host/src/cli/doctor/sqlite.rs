//! Read-only SQLite checks: `host.db`'s mode, schema version and integrity.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use zaun_community_engine::db::SCHEMA_VERSION;

use super::Report;

/// Rows of `integrity_check` output kept for the report.
const INTEGRITY_ROWS: u32 = 5;

/// `path` as an SQLite URI filename, every byte outside the unreserved set percent-encoded.
fn uri(path: &Path, query: &str) -> String {
    let mut out = String::from("file:");
    for &b in path.as_os_str().as_encoded_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out.push('?');
    out.push_str(query);
    out
}

/// Opens `path` with `SQLITE_OPEN_READ_ONLY`: no migration runs and the journal mode is not
/// changed. A WAL database whose last connection closed has no `-wal` file, and a read-only
/// connection would leave new `-wal` and `-shm` files behind; when `in_use` is false and
/// there is no `-wal`, the file is opened `immutable` instead, which creates nothing. While
/// the database is in use its `-wal` and `-shm` exist already and are shared as usual.
pub(in crate::cli) fn open_read_only(path: &Path, in_use: bool) -> Result<Connection, String> {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let query = if in_use || Path::new(&wal).exists() {
        "mode=ro"
    } else {
        "mode=ro&immutable=1"
    };
    let conn = Connection::open_with_flags(
        uri(path, query),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("cannot open read-only: {e}"))?;
    conn.busy_timeout(Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    Ok(conn)
}

/// `PRAGMA integrity_check`: `Ok` when SQLite answers `ok`, else its first problem.
pub(super) fn integrity(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA integrity_check({INTEGRITY_ROWS})"))
        .map_err(|e| format!("integrity_check: {e}"))?;
    let rows: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .and_then(Iterator::collect)
        .map_err(|e| format!("integrity_check: {e}"))?;
    match rows.as_slice() {
        [only] if only == "ok" => Ok(()),
        [] => Err("integrity_check returned nothing".to_owned()),
        [first, ..] => Err(format!(
            "integrity_check found problems ({} shown at most): {first}",
            INTEGRITY_ROWS
        )),
    }
}

/// What a `user_version` means for this binary.
pub(super) fn schema_verdict(found: i64) -> (super::Level, String) {
    use super::Level;
    let known = i64::from(SCHEMA_VERSION);
    if found == known {
        (
            Level::Ok,
            format!("version {found}, the one this binary expects"),
        )
    } else if found == 0 {
        (
            Level::Warn,
            format!("version 0: no schema yet; `run` creates version {known}"),
        )
    } else if (1..known).contains(&found) {
        (
            Level::Warn,
            format!("version {found}; `run` migrates it to {known} (back it up first)"),
        )
    } else {
        (
            Level::Fail,
            format!(
                "version {found} is not one this binary knows (up to {known}): use the \
                 zaun-host that wrote it, or restore a backup"
            ),
        )
    }
}

/// `host.db`: present, mode exactly 0600 (the engine refuses anything else,
/// `zaun-community-engine` `db/file.rs`), schema version, integrity.
pub(super) fn host_db(path: &Path, in_use: bool, report: &mut Report) {
    let label = "host.db";
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            report.fail(
                label,
                format!("{}: {e} (zaun-host init creates it)", path.display()),
            );
            return;
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode != 0o600 {
            report.fail(
                label,
                format!(
                    "{} has mode {mode:o}; the engine opens it only at 600 (chmod 600)",
                    path.display()
                ),
            );
            return;
        }
    }
    let conn = match open_read_only(path, in_use) {
        Ok(c) => c,
        Err(why) => {
            report.fail(label, why);
            return;
        }
    };
    let version: rusqlite::Result<i64> =
        conn.pragma_query_value(None, "user_version", |row| row.get(0));
    let version = match version {
        Ok(v) => v,
        Err(e) => {
            report.fail(label, format!("not a readable SQLite database: {e}"));
            return;
        }
    };
    report.ok(label, format!("mode 600, {} bytes", meta.len()));
    let (level, detail) = schema_verdict(version);
    report.push(level, "host.db schema", detail);
    match integrity(&conn) {
        Ok(()) => report.ok("host.db integrity", "integrity_check ok"),
        Err(why) => report.fail("host.db integrity", why),
    }
}
