//! The configuration file, the data directory and its modes (the locks, the store and the
//! address: `store.rs`).

use std::path::Path;

use super::Report;
use crate::prelude::*;

/// The `simplex-client` store file in `simplex/` (`client/spawn.rs`, `STORE_FILE`).
pub(in crate::cli) const CHAT_DB: &str = "chat.db";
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
    let l = &config.limits;
    report.ok(
        "limits",
        format!(
            "preset {}, {} rule(s) set by hand; duplicates {}, strikes {}, raid at {} joins",
            l.preset,
            l.rules.len(),
            l.abuse.duplicates,
            l.abuse.strikes,
            l.abuse.raid_joins
        ),
    );
    if l.abuse.duplicates == 0 || l.abuse.strikes == 0 || l.abuse.raid_joins == 0 {
        report.warn(
            "limits",
            "a defence is off (duplicates, strikes or raid_joins = 0): floods meet only the \
             plain budgets"
                .to_owned(),
        );
    }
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
pub(super) fn dir_mode(
    report: &mut Report,
    label: &str,
    dir: &Path,
    meta: &std::fs::Metadata,
    hint: &str,
) {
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
