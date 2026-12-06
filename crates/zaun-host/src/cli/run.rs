//! `zaun-host run`: serve until killed.
//!
//! Signals: without a signal-handling dependency (and with `unsafe_code` denied), SIGINT and
//! SIGTERM keep their default action and end the process at once. That is crash-safe: the
//! engine's `host.db` and the `simplex-client` store are SQLite in WAL mode, so a kill loses
//! at most transactions that never committed. Committed outbox rows are delivered again on
//! restart, and messages that arrive while the host is down wait on the SMP relays. The
//! library's [`Host::shutdown`](crate::Host::shutdown) is the clean path for embedders.

use std::sync::Arc;

use crate::bots::{EngineBotControl, UpdateChecks};
use crate::config::FileConfig;
use crate::control::ControlServer;
use crate::error::HostError;
use crate::host::Host;
use crate::host_config::HostConfig;
use crate::log::Logger;
use crate::private_file;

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
pub(super) fn run(config: &FileConfig) -> Result<(), HostError> {
    // host.db, the store and the bots' data live here: refuse to serve from a directory
    // others can read or write (`zaun-host doctor` reports the same).
    private_file::check_private_dir(config.layout().dir())?;
    let log = Logger::new(config.log_level);
    let host_config = HostConfig::from_file(config)?;
    let mut host = Host::start(host_config)?;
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
    host.wait();
    drop(checks);
    drop(control);
    Err(HostError::Invalid("the SimpleX client stopped"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::private_file::PrivateFileError;

    #[test]
    fn run_refuses_a_data_directory_open_to_others_before_starting() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o750)).unwrap();
        let config = FileConfig::parse(&crate::config::render(dir.path(), &[], &[])).unwrap();
        let err = run(&config).unwrap_err();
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
