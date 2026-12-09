//! Every check in order, the report as printed, and the command itself.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::{Env, Level, Report, files, keys, memory, servers, sqlite, store, updates, volume};
use crate::prelude::*;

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
    updates::LABEL,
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
                let in_use = store::locks(&layout, &mut report);
                sqlite::host_db(&layout.host_db(), in_use, &mut report);
                store::simplex_store(&layout, in_use, &mut report);
                store::address(&layout, &mut report);
                updates::check(&config, &mut report);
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
pub(in crate::cli) fn doctor(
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
