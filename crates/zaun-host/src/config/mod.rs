//! The operator's TOML configuration (`hosting.md`, "Configuration").
//!
//! The file holds **no secrets**: unknown keys (`passphrase`, `key`, …) are refused, server
//! addresses carrying a password are refused, and error messages never echo values.

mod creation;
mod error;
mod servers;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde::Deserialize;
use zaun_community_engine::CreationPolicy;
use zaun_community_protocol::limits::{IN_FLIGHT_DEFAULT, IN_FLIGHT_MAX, IN_FLIGHT_MIN};

use creation::CreationMode;
pub use error::ConfigError;
pub use servers::render;

use crate::layout::Layout;
use crate::log::Level;

/// Connections a host accepts by default.
pub const DEFAULT_MAX_CONNECTIONS: usize = 1000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    data_dir: PathBuf,
    smp_servers: Vec<String>,
    #[serde(default)]
    xftp_servers: Vec<String>,
    #[serde(default = "default_max_connections")]
    max_connections: usize,
    #[serde(default = "default_in_flight")]
    in_flight_window: u32,
    #[serde(default)]
    community_creation: CreationMode,
    #[serde(default)]
    creation_allow_list: Vec<String>,
    #[serde(default)]
    log_level: Level,
    #[serde(default)]
    passphrase_file: Option<PathBuf>,
}

const fn default_max_connections() -> usize {
    DEFAULT_MAX_CONNECTIONS
}

const fn default_in_flight() -> u32 {
    IN_FLIGHT_DEFAULT
}

/// A validated configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileConfig {
    /// The data directory (`host.key`, `host.db`, `simplex/`).
    pub data_dir: PathBuf,
    /// SMP relays the host creates its queues on (at least one; no defaults, ADR-0015).
    pub smp_servers: Vec<String>,
    /// XFTP servers (optional; none means no file transfer).
    pub xftp_servers: Vec<String>,
    /// Most connections (accepted plus connecting) the host keeps.
    pub max_connections: usize,
    /// Per-member in-flight window (32–64, specification §10.5).
    pub in_flight_window: u32,
    /// Who may create communities.
    pub creation: CreationPolicy,
    /// Log verbosity.
    pub log_level: Level,
    /// The store passphrase file (default `<data_dir>/simplex.key`); `ZAUN_HOST_PASSPHRASE`
    /// overrides it.
    pub passphrase_file: PathBuf,
}

impl FileConfig {
    /// Parses and validates TOML text.
    ///
    /// # Errors
    /// [`ConfigError`] naming the offending key, never its value.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let raw: RawConfig = toml::from_str(text).map_err(|e| ConfigError::syntax(text, &e))?;
        servers::check("smp_servers", &raw.smp_servers, servers::Kind::Smp)?;
        servers::check("xftp_servers", &raw.xftp_servers, servers::Kind::Xftp)?;
        if raw.smp_servers.is_empty() {
            return Err(ConfigError::NoSmpServers);
        }
        if !(1..=1_000_000).contains(&raw.max_connections) {
            return Err(ConfigError::Range("max_connections", "1..=1000000"));
        }
        if !(IN_FLIGHT_MIN..=IN_FLIGHT_MAX).contains(&raw.in_flight_window) {
            return Err(ConfigError::Range("in_flight_window", "32..=64"));
        }
        let creation = creation::policy(raw.community_creation, &raw.creation_allow_list)?;
        let layout = Layout::new(raw.data_dir.clone());
        Ok(Self {
            passphrase_file: raw
                .passphrase_file
                .unwrap_or_else(|| layout.passphrase_file()),
            data_dir: raw.data_dir,
            smp_servers: raw.smp_servers,
            xftp_servers: raw.xftp_servers,
            max_connections: raw.max_connections,
            in_flight_window: raw.in_flight_window,
            creation,
            log_level: raw.log_level,
        })
    }

    /// Reads and validates the file at `path`.
    ///
    /// # Errors
    /// [`ConfigError`] when it cannot be read or is invalid.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text)
    }

    /// The data directory layout.
    #[must_use]
    pub fn layout(&self) -> Layout {
        Layout::new(self.data_dir.clone())
    }
}

/// Checks server lists as [`FileConfig::parse`] does (parse, `smp://`/`xftp://`, no password).
pub(crate) fn check_servers(smp: &[String], xftp: &[String]) -> Result<(), ConfigError> {
    servers::check("smp_servers", smp, servers::Kind::Smp)?;
    servers::check("xftp_servers", xftp, servers::Kind::Xftp)
}
