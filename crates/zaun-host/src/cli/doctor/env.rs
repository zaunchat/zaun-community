//! [`Env`]: what doctor reads from the process environment.

use std::path::{Path, PathBuf};

use crate::keys::passphrase::{
    CREDENTIAL_NAME, CREDENTIALS_DIR_ENV, PASSPHRASE_ENV, PassphraseSource,
};

/// What doctor reads from the process environment, passed in so tests do not depend on it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Env {
    /// Whether `ZAUN_HOST_PASSPHRASE` is set (its value is never shown).
    pub(crate) passphrase_env: bool,
    /// The text of `/proc/meminfo`, when it could be read.
    pub(crate) meminfo: Option<String>,
    /// `$CREDENTIALS_DIRECTORY/zaun-host-passphrase`, when it is set and there.
    pub(crate) credential: Option<PathBuf>,
    /// `--passphrase-file`.
    pub(crate) passphrase_flag: Option<PathBuf>,
    /// The text of `/proc/self/mountinfo`, when it could be read.
    pub(crate) mountinfo: Option<String>,
    /// Where sysfs is mounted (`/sys`).
    pub(crate) sys: PathBuf,
}

impl Env {
    pub(super) fn current(passphrase_flag: Option<PathBuf>) -> Self {
        Self {
            passphrase_env: std::env::var_os(PASSPHRASE_ENV).is_some(),
            meminfo: std::fs::read_to_string("/proc/meminfo").ok(),
            credential: std::env::var_os(CREDENTIALS_DIR_ENV)
                .map(|d| PathBuf::from(d).join(CREDENTIAL_NAME))
                .filter(|p| p.is_file()),
            passphrase_flag,
            mountinfo: std::fs::read_to_string("/proc/self/mountinfo").ok(),
            sys: PathBuf::from("/sys"),
        }
    }

    /// Where the store passphrase comes from, as `run` would pick it.
    pub(super) fn passphrase(&self, configured: &Path) -> PassphraseSource {
        PassphraseSource::pick(
            self.passphrase_flag.as_deref(),
            self.passphrase_env,
            self.credential.clone(),
            configured,
        )
    }
}
