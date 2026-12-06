//! The configuration file, the data directory, the secret files, the locks and the address.

use std::fs::File;
use std::path::Path;

use zaun_community_protocol::crypto::host_id;

use super::{Report, sqlite};
use crate::config::FileConfig;
use crate::keyfile;
use crate::layout::Layout;
use crate::lock::{self, LockState};
use crate::passphrase::{PASSPHRASE_ENV, Passphrase};
use crate::private_file;

/// The `simplex-client` store file in `simplex/` (`client/spawn.rs`, `STORE_FILE`).
pub(super) const CHAT_DB: &str = "chat.db";
/// The lock `simplex-client` 0.5 holds while a client has the store open
/// (`client/spawn.rs`, `LOCK_FILE`).
pub(super) const CHAT_DB_LOCK: &str = "chat.db.lock";

/// Permission bits, or `None` where the platform has none.
fn mode(meta: &std::fs::Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode() & 0o7777)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

/// Loads and validates the configuration with [`FileConfig::load`], the same rules `run` uses.
pub(super) fn config(path: &Path, report: &mut Report) -> Option<FileConfig> {
    let config = match FileConfig::load(path) {
        Ok(c) => c,
        Err(e) => {
            report.fail("config", e.to_string());
            return None;
        }
    };
    report.ok("config", format!("{} parses and validates", path.display()));
    if let Some(m) = std::fs::metadata(path).ok().as_ref().and_then(mode)
        && m & 0o022 != 0
    {
        report.warn(
            "config mode",
            format!(
                "{} has mode {m:o}: whoever else can write it chooses data_dir and the relays \
                 (chmod go-w)",
                path.display()
            ),
        );
    }
    Some(config)
}

/// Checks the data directory; `true` when it is a directory the other checks can look in.
pub(super) fn data_dir(dir: &Path, report: &mut Report) -> bool {
    let meta = match std::fs::metadata(dir) {
        Ok(m) => m,
        Err(e) => {
            report.fail(
                "data_dir",
                format!(
                    "{}: {e} (zaun-host init --data-dir creates it)",
                    dir.display()
                ),
            );
            return false;
        }
    };
    if !meta.is_dir() {
        report.fail("data_dir", format!("{} is not a directory", dir.display()));
        return false;
    }
    // `run` refuses a data directory open to group or others, so doctor fails it too.
    match private_file::check_private_dir(dir) {
        Ok(()) => dir_mode(report, "data_dir", dir, &meta, "init makes it 700"),
        Err(e) => report.fail("data_dir", format!("{e}: `run` refuses it")),
    }
    true
}

/// A directory holding secret files: writable by group or others fails, readable warns.
fn dir_mode(report: &mut Report, label: &str, dir: &Path, meta: &std::fs::Metadata, hint: &str) {
    match mode(meta) {
        Some(m) if m & 0o022 != 0 => report.fail(
            label,
            format!(
                "{} has mode {m:o}: group or others can replace the files in it (chmod 700)",
                dir.display()
            ),
        ),
        Some(m) if m & 0o055 != 0 => report.warn(
            label,
            format!(
                "{} has mode {m:o}: group or others can list it; {hint} (chmod 700)",
                dir.display()
            ),
        ),
        Some(m) => report.ok(label, format!("{} (mode {m:o})", dir.display())),
        None => report.ok(label, format!("{} exists", dir.display())),
    }
}

/// The host key and the store passphrase, through the loaders `run` uses (mode 0600 or
/// stricter, size). Only the host id, which is public, is shown.
pub(super) fn secrets(config: &FileConfig, passphrase_env: bool, report: &mut Report) {
    match keyfile::load(&config.layout().host_key()) {
        Ok(key) => report.ok(
            "host.key",
            format!(
                "mode ok, 64 bytes, host id {}",
                host_id(&key.public_key()).to_b64()
            ),
        ),
        Err(e) => report.fail("host.key", e.to_string()),
    }
    let passphrase = if passphrase_env {
        Passphrase::from_env_or_file(&config.passphrase_file)
            .map(|_| format!("from ${PASSPHRASE_ENV} (the file is not read)"))
    } else {
        Passphrase::read_file(&config.passphrase_file)
            .map(|_| format!("{} (mode ok)", config.passphrase_file.display()))
    };
    match passphrase {
        Ok(detail) => report.ok("store passphrase", detail),
        Err(e) => report.fail("store passphrase", e.to_string()),
    }
}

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
