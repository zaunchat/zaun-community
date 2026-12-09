//! `zaun-host backup DIR`: a consistent copy of the host's state into a new directory,
//! safe while `run` serves.

use std::path::Path;

use super::backup_layout::{CHAT_DB, KEYS, KV_DB, key_paths};
use super::copy;
use crate::files::{EXPRESSIONS, FOLDER};
use crate::prelude::*;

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
    let in_use = StoreLock::is_held(&layout.simplex_dir());
    let (store, bots) = databases(&layout, dir, in_use)?;
    let files = layout.simplex_dir().join(FOLDER);
    let attachments = match files.is_dir() {
        true => copy::tree(&files, &dir.join("simplex").join(FOLDER))?,
        false => 0,
    };
    // Custom emoji, sticker and avatar images (§8.16, §8.3), named by community and hash.
    let images = layout.simplex_dir().join(EXPRESSIONS);
    let expressions = match images.is_dir() {
        true => copy::tree(&images, &dir.join("simplex").join(EXPRESSIONS))?,
        false => 0,
    };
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
    say!("  {expressions} custom emoji, sticker and avatar images");
    say!("  key files: {}", keys.join(", "));
    say!("  it holds every secret of this host: keep it on encrypted storage");
    Ok(())
}

/// The databases alone, into the new directory `dir`: `host.db`, `simplex/chat.db` when
/// there is one, and each bot's `kv.db` (what a self-update keeps to roll back, ADR-0021 §4).
/// Returns whether there was a SimpleX store, and how many bot stores were copied.
pub(crate) fn databases(
    layout: &Layout,
    dir: &Path,
    in_use: bool,
) -> Result<(bool, usize), HostError> {
    copy::private_dir(dir)?;
    copy::sqlite_copy(&layout.host_db(), &dir.join("host.db"), in_use)?;
    let chat = layout.simplex_dir().join(CHAT_DB);
    let store = chat.exists();
    if store {
        copy::private_dir(&dir.join("simplex"))?;
        copy::sqlite_copy(&chat, &dir.join("simplex").join(CHAT_DB), in_use)?;
    }
    let bots = bot_stores(&layout.bots_dir(), &dir.join("bots"), in_use)?;
    Ok((store, bots))
}

/// A consistent copy of `host.db` alone at the new file `to` (an update's preflight).
pub(crate) fn host_db(layout: &Layout, to: &Path, in_use: bool) -> Result<(), HostError> {
    copy::sqlite_copy(&layout.host_db(), to, in_use)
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
