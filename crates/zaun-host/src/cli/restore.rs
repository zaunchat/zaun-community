//! `zaun-host restore DIR`: a backup put back, with the host stopped, under a new
//! incarnation.

use std::path::Path;

use super::backup_layout::{CHAT_DB, KEYS, KV_DB, key_paths};
use super::copy;
use crate::files::{EXPRESSIONS, FOLDER};
use crate::prelude::*;

/// `zaun-host restore DIR`: puts the backup in `dir` back, with the host stopped.
pub(super) fn restore(config: &FileConfig, dir: &Path) -> Result<(), HostError> {
    let layout = config.layout();
    let db = dir.join("host.db");
    if !db.is_file() || !dir.join(KEYS[0]).is_file() {
        return Err(HostError::Invalid(
            "not a backup: it needs host.db and host.key (zaun-host backup makes one)",
        ));
    }
    copy::private_dir(layout.dir())?;
    let _lock = StoreLock::acquire(&layout.simplex_dir())?;
    databases(&layout, dir, true)?;
    for folder in [FOLDER, EXPRESSIONS] {
        let files = dir.join("simplex").join(folder);
        let target = layout.simplex_dir().join(folder);
        copy::remove_tree(&target)?;
        if files.is_dir() {
            copy::tree(&files, &target)?;
        }
    }
    for (name, path) in KEYS.iter().zip(key_paths(config)) {
        let from = dir.join(name);
        if from.is_file() {
            copy::replace_file(&from, path)?;
        }
    }
    say!("restored {} from {}", layout.dir().display(), dir.display());
    say!("  host.db has a new incarnation: clients drop their cursors and resync");
    Ok(())
}

/// Puts back the databases a backup (or [`super::backup::databases`]) holds: `host.db`,
/// `simplex/chat.db` and each bot's `kv.db`, with the host stopped and its lock held by the
/// caller. `new_incarnation`: give `host.db` a new incarnation, so clients resync (needed
/// whenever the backup is older than what clients have seen).
pub(crate) fn databases(
    layout: &Layout,
    dir: &Path,
    new_incarnation: bool,
) -> Result<(), HostError> {
    copy::replace_db(&dir.join("host.db"), &layout.host_db())?;
    if new_incarnation {
        // At once: a restore that fails later must not leave the old incarnation on a
        // database that numbers its streams again.
        zaun_community_engine::db::incarnation::regenerate_at(&layout.host_db())?;
    }
    let chat = dir.join("simplex").join(CHAT_DB);
    if chat.is_file() {
        copy::replace_db(&chat, &layout.simplex_dir().join(CHAT_DB))?;
    }
    if let Ok(entries) = std::fs::read_dir(dir.join("bots")) {
        for entry in entries.flatten() {
            let to = layout.bots_dir().join(entry.file_name());
            copy::private_dir(&to)?;
            copy::replace_db(&entry.path().join(KV_DB), &to.join(KV_DB))?;
        }
    }
    Ok(())
}
