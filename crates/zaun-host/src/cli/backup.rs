//! `backup DIR` and `restore DIR` (`hosting.md`, "Backups").
//!
//! A backup is a new directory (mode 0700) laid out like a data directory: `host.db` and
//! `simplex/chat.db` as consistent SQLite copies (`VACUUM INTO`, safe while `run` serves),
//! `simplex/zaun-attachments/`, each `bots/<id>/kv.db`, and the key files `host.key`,
//! `secret.key` and `simplex.key` (those that are files; a passphrase from the environment
//! or a credential is not copied). `restore` puts it back with the host stopped, then gives
//! `host.db` a new incarnation (§6.3), so every client drops its cursors and resyncs instead
//! of skipping the events numbered again since the backup.

mod copy;

use std::path::Path;

use crate::config::FileConfig;
use crate::error::HostError;
use crate::files::FOLDER;
use crate::lock::StoreLock;

/// The SimpleX store file (`client/spawn.rs`, `STORE_FILE`).
const CHAT_DB: &str = "chat.db";
/// A hosted bot's storage in its `bots/<id>/` directory.
const KV_DB: &str = "kv.db";
/// The key files as a backup names them.
const KEYS: [&str; 3] = ["host.key", "secret.key", "simplex.key"];

/// The configured paths of [`KEYS`], in order.
fn key_paths(config: &FileConfig) -> [&Path; 3] {
    [
        &config.host_key_file,
        &config.secret_key_file,
        &config.passphrase_file,
    ]
}

/// `zaun-host backup DIR`: copies the host's state into the new directory `dir`.
pub(super) fn backup(config: &FileConfig, dir: &Path) -> Result<(), HostError> {
    let layout = config.layout();
    if dir.exists() {
        return Err(HostError::Io {
            path: dir.to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "already exists; a backup goes into a new directory",
            ),
        });
    }
    copy::private_dir(dir)?;
    let in_use = StoreLock::is_held(&layout.simplex_dir());
    copy::sqlite_copy(&layout.host_db(), &dir.join("host.db"), in_use)?;
    let chat = layout.simplex_dir().join(CHAT_DB);
    let store = chat.exists();
    if store {
        copy::private_dir(&dir.join("simplex"))?;
        copy::sqlite_copy(&chat, &dir.join("simplex").join(CHAT_DB), in_use)?;
    }
    let files = layout.simplex_dir().join(FOLDER);
    let attachments = match files.is_dir() {
        true => copy::tree(&files, &dir.join("simplex").join(FOLDER))?,
        false => 0,
    };
    let bots = bot_stores(&layout.bots_dir(), &dir.join("bots"), in_use)?;
    let mut keys = Vec::new();
    for (name, path) in KEYS.iter().zip(key_paths(config)) {
        if path.is_file() {
            copy::private_copy(path, &dir.join(name))?;
            keys.push(*name);
        }
    }
    say!("backup of {} in {}", layout.dir().display(), dir.display());
    say!("  host.db{}", if store { ", simplex/chat.db" } else { "" });
    say!("  {attachments} attachment files, {bots} bot stores");
    say!("  key files: {}", keys.join(", "));
    say!("  it holds every secret of this host: keep it on encrypted storage");
    Ok(())
}

/// Copies each `<from>/<id>/kv.db` to `<to>/<id>/kv.db`; returns how many.
fn bot_stores(from: &Path, to: &Path, in_use: bool) -> Result<usize, HostError> {
    let Ok(entries) = std::fs::read_dir(from) else {
        return Ok(0);
    };
    let mut copied = 0;
    for entry in entries.flatten() {
        let kv = entry.path().join(KV_DB);
        if kv.is_file() {
            let target = to.join(entry.file_name());
            copy::private_dir(&target)?;
            copy::sqlite_copy(&kv, &target.join(KV_DB), in_use)?;
            copied += 1;
        }
    }
    Ok(copied)
}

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
    copy::replace_db(&db, &layout.host_db())?;
    // At once: a restore that fails later must not leave the old incarnation on a database
    // that numbers its streams again.
    zaun_community_engine::db::incarnation::regenerate_at(&layout.host_db())?;
    let chat = dir.join("simplex").join(CHAT_DB);
    if chat.is_file() {
        copy::replace_db(&chat, &layout.simplex_dir().join(CHAT_DB))?;
    }
    let files = dir.join("simplex").join(FOLDER);
    let target = layout.simplex_dir().join(FOLDER);
    copy::remove_tree(&target)?;
    if files.is_dir() {
        copy::tree(&files, &target)?;
    }
    if let Ok(entries) = std::fs::read_dir(dir.join("bots")) {
        for entry in entries.flatten() {
            let to = layout.bots_dir().join(entry.file_name());
            copy::private_dir(&to)?;
            copy::replace_db(&entry.path().join(KV_DB), &to.join(KV_DB))?;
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
