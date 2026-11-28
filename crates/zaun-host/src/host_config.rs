//! What a [`Host`](crate::Host) needs to start, for the daemon and the embedded host alike.

use std::path::PathBuf;

use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::crypto::SecretKey;

use crate::budget::TEXT_BUDGET;
use crate::config::{DEFAULT_MAX_CONNECTIONS, FileConfig};
use crate::error::HostError;
use crate::keyfile;
use crate::log::Level;
use crate::passphrase::Passphrase;

/// The SimpleX display name a new host store starts with.
pub const DEFAULT_DISPLAY_NAME: &str = "Zaun community host";

/// Everything a host needs. `Debug` redacts the key and the passphrase.
#[derive(Debug, Clone)]
pub struct HostConfig {
    /// Where `host.db` lives.
    pub data_dir: PathBuf,
    /// The host's own `simplex-client` store directory. The embedded host must point this at
    /// a directory of its own, never the user's personal chat store (ADR-0012).
    pub simplex_dir: PathBuf,
    /// The host signing key.
    pub host_key: SecretKey,
    /// The `simplex-client` store passphrase.
    pub passphrase: Passphrase,
    /// SMP relays (at least one: no hidden default providers, ADR-0015).
    pub smp_servers: Vec<String>,
    /// XFTP servers (may be empty).
    pub xftp_servers: Vec<String>,
    /// Soft cap on connections; address requests beyond it are rejected.
    pub max_connections: usize,
    /// Per-member in-flight window (32–64).
    pub in_flight_window: u32,
    /// Who may create communities on this host.
    pub creation: CreationPolicy,
    /// The SimpleX profile name a new store starts with.
    pub display_name: String,
    /// Log verbosity.
    pub log_level: Level,
}

impl HostConfig {
    /// A configuration with defaults: the store in `<data_dir>/simplex`, closed creation.
    #[must_use]
    pub fn new(
        data_dir: impl Into<PathBuf>,
        host_key: SecretKey,
        passphrase: Passphrase,
        smp_servers: Vec<String>,
    ) -> Self {
        let data_dir = data_dir.into();
        Self {
            simplex_dir: data_dir.join("simplex"),
            data_dir,
            host_key,
            passphrase,
            smp_servers,
            xftp_servers: Vec::new(),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            in_flight_window: zaun_community_protocol::limits::IN_FLIGHT_DEFAULT,
            creation: CreationPolicy::Closed,
            display_name: DEFAULT_DISPLAY_NAME.to_owned(),
            log_level: Level::Info,
        }
    }

    /// The daemon's configuration: `host.key` from the data directory, the passphrase from
    /// `ZAUN_HOST_PASSPHRASE` or the passphrase file.
    ///
    /// # Errors
    /// [`HostError`] when the key or the passphrase is missing or unsafe.
    pub fn from_file(file: &FileConfig) -> Result<Self, HostError> {
        let layout = file.layout();
        let key = keyfile::load(&layout.host_key())?;
        let passphrase = Passphrase::from_env_or_file(&file.passphrase_file)?;
        let mut config = Self::new(
            file.data_dir.clone(),
            key,
            passphrase,
            file.smp_servers.clone(),
        );
        config.simplex_dir = layout.simplex_dir();
        config.xftp_servers.clone_from(&file.xftp_servers);
        config.max_connections = file.max_connections;
        config.in_flight_window = file.in_flight_window;
        config.creation = file.creation.clone();
        config.log_level = file.log_level;
        Ok(config)
    }

    /// The engine's configuration, with the text budget `simplex-client` allows.
    #[must_use]
    pub fn engine_config(&self) -> EngineConfig {
        EngineConfig {
            text_budget: TEXT_BUDGET,
            in_flight_window: self.in_flight_window,
            creation: self.creation.clone(),
            ..EngineConfig::default()
        }
    }

    /// Every relay address for `simplex-client`: SMP first, then XFTP.
    #[must_use]
    pub fn relays(&self) -> Vec<String> {
        self.smp_servers
            .iter()
            .chain(&self.xftp_servers)
            .cloned()
            .collect()
    }

    /// Refuses a configuration that would make `simplex-client` fall back to public presets.
    pub(crate) fn validate(&self) -> Result<(), HostError> {
        if self.smp_servers.is_empty() {
            return Err(HostError::Invalid(
                "no SMP server configured; zaun-host has no default servers",
            ));
        }
        crate::config::check_servers(&self.smp_servers, &self.xftp_servers)?;
        if self.max_connections == 0 {
            return Err(HostError::Invalid("max_connections must be at least 1"));
        }
        if self.simplex_dir == self.data_dir {
            return Err(HostError::Invalid(
                "the SimpleX store needs its own directory, not the data directory",
            ));
        }
        Ok(())
    }
}
