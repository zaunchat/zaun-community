//! The key files and the store passphrase, through the loaders `run` uses (mode 0600 or
//! stricter, owner, size), at the paths the configuration names (`[keys]`). Only the host
//! id, which is public, is shown.

use zaun_community_protocol::crypto::host_id;

use super::Report;
use crate::config::FileConfig;
use crate::keys::keyfile;
use crate::keys::passphrase::PassphraseSource;
use crate::keys::secret_file;

/// Checks `host.key`, `secret.key` and the store passphrase from `source`.
pub(super) fn secrets(config: &FileConfig, source: &PassphraseSource, report: &mut Report) {
    match keyfile::load(&config.host_key_file) {
        Ok(key) => report.ok(
            "host.key",
            format!(
                "{}: mode ok, 64 bytes, host id {}",
                config.host_key_file.display(),
                host_id(&key.public_key()).to_b64()
            ),
        ),
        Err(e) => report.fail("host.key", e.to_string()),
    }
    let path = &config.secret_key_file;
    if path.exists() {
        match secret_file::load(path) {
            Ok(_) => report.ok(
                "secret.key",
                format!("{}: mode ok, 32 bytes", path.display()),
            ),
            Err(e) => report.fail("secret.key", e.to_string()),
        }
    } else {
        report.warn(
            "secret.key",
            format!(
                "{} is not there yet: the next run makes it (a host from before it)",
                path.display()
            ),
        );
    }
    match source.read() {
        Ok(_) => report.ok("store passphrase", format!("from {}", source.describe())),
        Err(e) => report.fail("store passphrase", e.to_string()),
    }
}
