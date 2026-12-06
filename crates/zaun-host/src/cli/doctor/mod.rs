//! `zaun-host doctor`: offline, read-only checks an operator runs before or while hosting.
//!
//! Each check reports `ok`, `warn` or `FAIL` with a one-line reason (`skip` when an earlier
//! failure leaves nothing to check), and any `FAIL` makes the command exit non-zero.
//!
//! Doctor connects to nothing: it opens no socket and contacts no relay, configured or
//! preset. It never holds the store lock, never opens the engine or the SimpleX client, and
//! opens `host.db` and `simplex/chat.db` with SQLite's read-only flag, so it is safe while
//! `run` is serving. It creates no file; reading a database that has a `-wal` file, SQLite
//! may rebuild its `-shm` index (`sqlite::open_read_only`). Its output names paths, modes, counts and server hosts; it never holds
//! keys, passphrases, server fingerprints or the host's address.

mod files;
mod keys;
mod memory;
mod servers;
pub(super) mod sqlite;
#[cfg(test)]
mod tests;
mod volume;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::error::HostError;
use crate::keys::passphrase::{
    CREDENTIAL_NAME, CREDENTIALS_DIR_ENV, PASSPHRASE_ENV, PassphraseSource,
};

/// How one check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Level {
    /// Nothing to do.
    Ok,
    /// Works, but the operator should look.
    Warn,
    /// `run` would refuse to start or would misbehave.
    Fail,
    /// Not checked, because an earlier check failed.
    Skip,
}

impl Level {
    const fn tag(self) -> &'static str {
        match self {
            Self::Ok => "ok  ",
            Self::Warn => "warn",
            Self::Fail => "FAIL",
            Self::Skip => "skip",
        }
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    /// What was checked.
    pub(crate) label: String,
    /// The outcome.
    pub(crate) level: Level,
    /// The reason, one line, without secrets.
    pub(crate) detail: String,
}

/// The checks so far.
#[derive(Debug, Default)]
pub(crate) struct Report(pub(crate) Vec<Check>);

impl Report {
    fn push(&mut self, level: Level, label: impl Into<String>, detail: impl Into<String>) {
        self.0.push(Check {
            label: label.into(),
            level,
            detail: detail.into(),
        });
    }

    pub(crate) fn ok(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.push(Level::Ok, label, detail);
    }

    pub(crate) fn warn(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.push(Level::Warn, label, detail);
    }

    pub(crate) fn fail(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.push(Level::Fail, label, detail);
    }

    fn skip_all(&mut self, labels: &[&str], why: &str) {
        for label in labels {
            self.push(Level::Skip, *label, why);
        }
    }

    /// How many checks came out at `level`.
    pub(crate) fn count(&self, level: Level) -> usize {
        self.0.iter().filter(|c| c.level == level).count()
    }

    /// The check called `label`, if it ran (for tests).
    #[cfg(test)]
    pub(crate) fn get(&self, label: &str) -> Option<&Check> {
        self.0.iter().find(|c| c.label == label)
    }
}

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
    fn current(passphrase_flag: Option<PathBuf>) -> Self {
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
    fn passphrase(&self, configured: &Path) -> PassphraseSource {
        PassphraseSource::pick(
            self.passphrase_flag.as_deref(),
            self.passphrase_env,
            self.credential.clone(),
            configured,
        )
    }
}

/// Checks that need the configuration.
const NEED_CONFIG: &[&str] = &["smp_servers", "xftp_servers", "data_dir"];
/// Checks that need the data directory.
const NEED_DATA_DIR: &[&str] = &[
    "host.key",
    "secret.key",
    "store passphrase",
    volume::LABEL,
    "lock",
    "host.db",
    "simplex/",
    "address",
];

/// Runs every check against the configuration at `config_path`.
pub(crate) fn checks(config_path: &Path, env: &Env) -> Report {
    let mut report = Report::default();
    match files::config(config_path, &mut report) {
        Some(config) => {
            servers::check(&config, &mut report);
            let layout = config.layout();
            if files::data_dir(layout.dir(), &mut report) {
                keys::secrets(
                    &config,
                    &env.passphrase(&config.passphrase_file),
                    &mut report,
                );
                volume::check(
                    layout.dir(),
                    env.mountinfo.as_deref(),
                    &env.sys,
                    &mut report,
                );
                let in_use = files::locks(&layout, &mut report);
                sqlite::host_db(&layout.host_db(), in_use, &mut report);
                files::simplex_store(&layout, in_use, &mut report);
                files::address(&layout, &mut report);
            } else {
                report.skip_all(NEED_DATA_DIR, "no usable data directory");
            }
        }
        None => {
            report.skip_all(NEED_CONFIG, "the configuration did not load");
            report.skip_all(NEED_DATA_DIR, "the configuration did not load");
        }
    }
    memory::check(env.meminfo.as_deref(), &mut report);
    report
}

/// The report as `zaun-host doctor` prints it.
pub(crate) fn render(config_path: &Path, report: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "doctor: {} (offline, read-only)",
        config_path.display()
    );
    for c in &report.0 {
        let _ = writeln!(out, "  {}  {}: {}", c.level.tag(), c.label, c.detail);
    }
    let _ = write!(
        out,
        "summary: {} ok, {} warn, {} FAIL, {} skipped",
        report.count(Level::Ok),
        report.count(Level::Warn),
        report.count(Level::Fail),
        report.count(Level::Skip),
    );
    out
}

/// Runs `doctor` (`passphrase_flag`: `--passphrase-file`): prints the report and fails when
/// any check failed.
pub(super) fn doctor(
    config_path: &Path,
    passphrase_flag: Option<PathBuf>,
) -> Result<(), HostError> {
    let report = checks(config_path, &Env::current(passphrase_flag));
    say!("{}", render(config_path, &report));
    if report.count(Level::Fail) == 0 {
        Ok(())
    } else {
        Err(HostError::Invalid("doctor: some checks failed"))
    }
}
