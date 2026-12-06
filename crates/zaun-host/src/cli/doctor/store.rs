//! The locks, the SimpleX store and the address.

use std::fs::File;

use super::files::{CHAT_DB, CHAT_DB_LOCK, dir_mode};
use super::{Report, sqlite};
use crate::lock::{self, LockState};
use crate::prelude::*;

/// Whether a host, or another `simplex-client` program, has the store open. Read-only: the
/// lock files are opened, never created, and never held past the check. Returns `false`
/// only when neither lock is held (so the databases are not in use).
pub(super) fn locks(layout: &Layout, report: &mut Report) -> bool {
    let dir = layout.simplex_dir();
    let host = lock::state(&dir.join(lock::LOCK_FILE));
    let client = lock::state(&dir.join(CHAT_DB_LOCK));
    match (&host, &client) {
        (Ok(LockState::Held), _) => report.ok(
            "lock",
            format!("running: a zaun-host holds simplex/{}", lock::LOCK_FILE),
        ),
        (Ok(_), Ok(LockState::Held)) => report.warn(
            "lock",
            format!(
                "simplex/{CHAT_DB_LOCK} is held but simplex/{} is not: another simplex-client \
                 program has this store open; stop it before `run`",
                lock::LOCK_FILE
            ),
        ),
        (Ok(_), Ok(_)) => report.ok("lock", "not running: no process holds the store"),
        (Err(e), _) | (_, Err(e)) => report.warn("lock", format!("cannot tell: {e}")),
    }
    !matches!(
        (&host, &client),
        (
            Ok(LockState::Absent | LockState::Free),
            Ok(LockState::Absent | LockState::Free)
        )
    )
}

/// `simplex/` and its `chat.db`: absent before the first `run`; otherwise private and sound.
pub(super) fn simplex_store(layout: &Layout, in_use: bool, report: &mut Report) {
    let dir = layout.simplex_dir();
    let meta = match std::fs::metadata(&dir) {
        Ok(m) if m.is_dir() => m,
        Ok(_) => {
            report.fail("simplex/", format!("{} is not a directory", dir.display()));
            return;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            report.warn("simplex/", "not created yet: the first `run` makes it");
            return;
        }
        Err(e) => {
            report.fail("simplex/", format!("{}: {e}", dir.display()));
            return;
        }
    };
    dir_mode(
        report,
        "simplex/",
        &dir,
        &meta,
        "its files are 0600, and the systemd unit's UMask=0077 makes it 700",
    );
    let db = dir.join(CHAT_DB);
    let label = "simplex/chat.db";
    let file = match File::open(&db) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            report.warn(label, "not created yet: the first `run` makes it");
            return;
        }
        Err(e) => {
            report.fail(label, format!("{}: {e}", db.display()));
            return;
        }
    };
    if let Err(e) = private_file::check_private(&db, &file) {
        report.fail(label, e.to_string());
        return;
    }
    drop(file);
    match sqlite::open_read_only(&db, in_use).and_then(|c| sqlite::integrity(&c)) {
        Ok(()) => report.ok(
            label,
            "mode ok, SQLite integrity ok (its rows are sealed: only `run` can check the \
             passphrase against them)",
        ),
        Err(why) => report.fail(label, why),
    }
}

/// Whether `run` has written the address. Its contents are never shown here.
pub(super) fn address(layout: &Layout, report: &mut Report) {
    if layout.address_file().exists() {
        report.ok(
            "address",
            "made by an earlier run (`zaun-host address` prints it)",
        );
    } else {
        report.warn(
            "address",
            "none yet: start the host once, then `zaun-host address`",
        );
    }
}
