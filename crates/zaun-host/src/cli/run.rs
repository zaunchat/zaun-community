//! `zaun-host run`: serve until killed.
//!
//! Signals: without a signal-handling dependency (and with `unsafe_code` denied), SIGINT and
//! SIGTERM keep their default action and end the process at once. That is crash-safe: the
//! engine's `host.db` and the `simplex-client` store are SQLite in WAL mode, so a kill loses
//! at most transactions that never committed. Committed outbox rows are delivered again on
//! restart, and messages that arrive while the host is down wait on the SMP relays. The
//! library's [`Host::shutdown`](crate::Host::shutdown) is the clean path for embedders.
//!
//! Updates (ADR-0021): a start after a swap is the new version's trial (healthy once
//! [`Host::start`] returns, else rolled back and the old binary `exec`ed); while serving, the
//! update thread may stop the host to apply a release, which is then swapped in and `exec`ed.

use std::path::Path;
use std::sync::Arc;

use crate::bots::{EngineBotControl, UpdateChecks};
use crate::control::ControlServer;
use crate::host::{Host, HostConfig};
use crate::prelude::*;

/// Writes the address for `zaun-host address`, replacing the previous one.
fn write_address(config: &FileConfig, address: &str) -> Result<(), HostError> {
    let path = config.layout().address_file();
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => return Err(HostError::Io { path, source }),
    }
    let mut line = address.to_owned();
    line.push('\n');
    private_file::create(&path, line.as_bytes()).map_err(|e| HostError::Io {
        path,
        source: std::io::Error::other(e.to_string()),
    })
}

/// Runs `run`: starts the host and blocks until the SimpleX client stops.
pub(super) fn run(config: &FileConfig, config_path: &Path) -> Result<(), HostError> {
    use crate::update::{self, trial::Start};
    // host.db, the store and the bots' data live here: refuse to serve from a directory
    // others can read or write (`zaun-host doctor` reports the same).
    private_file::check_private_dir(config.layout().dir())?;
    let log = Logger::new(config.log_level);
    // Read before anything can replace it: after a swap, /proc/self/exe names the old file.
    let exe = std::env::current_exe().ok();
    let clock: Arc<dyn zaun_community_engine::clock::Clock> =
        Arc::new(zaun_community_engine::clock::SystemClock);
    let mut trial = match update::trial::on_start(
        &config.layout(),
        update::Version::current(),
        Arc::clone(&clock),
        log,
    )? {
        Start::Normal => None,
        Start::Trial(t) => Some(t),
        Start::RolledBack(old) => return Err(update::exec(&old).into()),
    };
    if let (Some(t), Some(exe)) = (trial.as_mut(), exe.clone()) {
        let limit = std::time::Duration::from_secs(u64::from(config.update.health_secs));
        t.watch(limit, move || {
            let e = update::exec(&exe);
            log.error(format_args!("update: cannot restart to roll back: {e}"));
            std::process::exit(70);
        })?;
    }
    let mut host = match (HostConfig::from_file(config).and_then(Host::start), trial) {
        (Ok(h), Some(t)) => {
            t.healthy()?;
            h
        }
        (Ok(h), None) => h,
        (Err(e), Some(t)) => {
            let old = t.failed(&e.to_string())?;
            return Err(update::exec(&old).into());
        }
        (Err(e), None) => return Err(e),
    };
    write_address(config, host.address())?;
    log.info(format_args!(
        "address written to {} (zaun-host address)",
        config.layout().address_file().display()
    ));
    // `zaun-host bot …` while serving (ADR-0019), and the registry update checks.
    let (control, checks) = match (config.bots.enabled, host.bot_admin()) {
        (true, Some(admin)) => {
            let socket = config.layout().control_socket();
            let quiet = Logger::new(crate::log::Level::Warn);
            let registries = crate::registry::load(&config.bots, quiet)?;
            let clock: Arc<dyn zaun_community_engine::clock::Clock> =
                Arc::new(zaun_community_engine::clock::SystemClock);
            let client = crate::registry::network_client(
                registries,
                config.bots.http_proxy.as_deref(),
                &config.layout().registry_seen(),
                Arc::clone(&clock),
            );
            let handler = Arc::new(EngineBotControl::new(
                admin,
                config.bots.allow_unsigned,
                host.bot_logs(),
                Some(Arc::new(client)),
                crate::bots::convert::policy(&config.bots),
            ));
            let checks = if config.bots.allow_update_checks {
                let auto = config.bots.auto_update == crate::config::AutoUpdate::WithinGrants;
                Some(UpdateChecks::start(Arc::clone(&handler), auto, clock, log)?)
            } else {
                None
            };
            (Some(ControlServer::start(&socket, handler, log)?), checks)
        }
        _ => (None, None),
    };
    let handoff = update::runner::Handoff::default();
    let target = update::install::target(exe.as_deref(), update::install::in_container());
    let updates = match update::Updater::new(config.update.clone(), config.layout(), clock) {
        Ok(updater) => {
            log.info(format_args!(
                "updates: {}, {} channel{}",
                config.update.mode.name(),
                config.update.channel.name(),
                match (&target, config.update.mode) {
                    (_, update::Mode::Off) => String::new(),
                    (update::install::Target::Container, _) => {
                        " (in a container: notify only; update the image)".to_owned()
                    }
                    (update::install::Target::Fixed(why), update::Mode::Auto) => {
                        format!(" (notify only: {why})")
                    }
                    _ => format!(", every {} h", config.update.check_hours),
                }
            ));
            Some(update::runner::Runner::start(
                updater,
                target,
                config_path.to_owned(),
                host.closer(),
                Arc::clone(&handoff),
                log,
            )?)
        }
        Err(e) => {
            log.warn(format_args!("updates off: {e}"));
            None
        }
    };
    host.wait();
    drop(updates);
    drop(checks);
    drop(control);
    let staged = handoff.lock().ok().and_then(|mut s| s.take());
    if let (Some(staged), Some(exe)) = (staged, exe) {
        // The store lock goes with the host.
        drop(host);
        let from = update::Version::current();
        match update::swap::swap(&config.layout(), &staged, &exe, from) {
            Ok(()) => log.info(format_args!(
                "update: {from} → {}: backed up and swapped; starting it",
                staged.version()
            )),
            Err(e) => log.error(format_args!(
                "update: {e}; nothing was replaced, starting {from} again"
            )),
        }
        return Err(update::exec(&exe).into());
    }
    Err(HostError::Invalid("the SimpleX client stopped"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::keys::private_file::PrivateFileError;

    #[test]
    fn run_refuses_a_data_directory_open_to_others_before_starting() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o750)).unwrap();
        let config = FileConfig::parse(&crate::config::render(dir.path(), &[], &[])).unwrap();
        let err = run(&config, &dir.path().join("zaun-host.toml")).unwrap_err();
        assert!(
            matches!(
                err,
                HostError::SecretFile(PrivateFileError::DirTooOpen { mode: 0o750, .. })
            ),
            "{err}"
        );
        assert!(err.to_string().contains("chmod 700"));
    }
}
