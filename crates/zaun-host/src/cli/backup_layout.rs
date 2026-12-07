//! `backup DIR` and `restore DIR` (`hosting.md`, "Backups").
//!
//! A backup is a new directory (mode 0700) laid out like a data directory: `host.db` and
//! `simplex/chat.db` as consistent SQLite copies (`VACUUM INTO`, safe while `run` serves),
//! `simplex/zaun-attachments/`, `simplex/zaun-expressions/`, each `bots/<id>/kv.db`, and the
//! key files `host.key`, `secret.key` and `simplex.key` (those that are files; a passphrase
//! from the environment or a credential is not copied). `restore` puts it back with the host stopped, then gives
//! `host.db` a new incarnation (§6.3), so every client drops its cursors and resyncs instead
//! of skipping the events numbered again since the backup.

use std::path::Path;

use crate::config::FileConfig;

/// The SimpleX store file (`client/spawn.rs`, `STORE_FILE`).
pub(super) const CHAT_DB: &str = "chat.db";
/// A hosted bot's storage in its `bots/<id>/` directory.
pub(super) const KV_DB: &str = "kv.db";
/// The key files as a backup names them.
pub(super) const KEYS: [&str; 3] = ["host.key", "secret.key", "simplex.key"];

/// The configured paths of [`KEYS`], in order.
pub(super) fn key_paths(config: &FileConfig) -> [&Path; 3] {
    [
        &config.host_key_file,
        &config.secret_key_file,
        &config.passphrase_file,
    ]
}
