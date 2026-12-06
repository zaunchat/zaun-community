//! The data directory layout (`hosting.md`, "Data directory layout").

use std::path::{Path, PathBuf};

/// Where everything lives under one data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    dir: PathBuf,
}

impl Layout {
    /// The layout rooted at `dir`.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The data directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `host.key`: the host signing key, mode 0600.
    #[must_use]
    pub fn host_key(&self) -> PathBuf {
        self.dir.join("host.key")
    }

    /// `secret.key`: the host secret (32 bytes, mode 0600) invitation secrets and the sealing
    /// key of secrets at rest derive from.
    #[must_use]
    pub fn secret_key(&self) -> PathBuf {
        self.dir.join("secret.key")
    }

    /// `host.db`: the engine's SQLite database.
    #[must_use]
    pub fn host_db(&self) -> PathBuf {
        self.dir.join("host.db")
    }

    /// `simplex/`: the host's own `simplex-client` store directory.
    #[must_use]
    pub fn simplex_dir(&self) -> PathBuf {
        self.dir.join("simplex")
    }

    /// `simplex.key`: the default passphrase file, mode 0600.
    #[must_use]
    pub fn passphrase_file(&self) -> PathBuf {
        self.dir.join("simplex.key")
    }

    /// `address`: the host's SimpleX address, written by `run` for `zaun-host address`.
    #[must_use]
    pub fn address_file(&self) -> PathBuf {
        self.dir.join("address")
    }

    /// `control.sock`: the local control socket for `zaun-host bot`, mode 0600, while `run`
    /// is serving.
    #[must_use]
    pub fn control_socket(&self) -> PathBuf {
        self.dir.join("control.sock")
    }

    /// `bots/`: installed packages, compiled code, and each bot's key, storage and log.
    #[must_use]
    pub fn bots_dir(&self) -> PathBuf {
        self.dir.join("bots")
    }

    /// `registry-seen.json`: the highest catalog serial accepted per registry id, so a
    /// registry's older catalog is refused (rollback). Only `zaun-host bot registry reset`
    /// forgets one.
    #[must_use]
    pub fn registry_seen(&self) -> PathBuf {
        self.dir.join("registry-seen.json")
    }

    /// `zaun-host.toml`: where `init` writes the configuration by default.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.dir.join("zaun-host.toml")
    }
}
