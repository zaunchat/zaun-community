//! The operator's TOML configuration (`hosting.md`, "Configuration").
//!
//! The file holds **no secrets**: unknown keys (`passphrase`, `key`, …) are refused, server
//! addresses carrying a password are refused, and error messages never echo values.

mod bots;
#[cfg(test)]
mod bots_tests;
mod creation;
mod error;
mod registry;
#[cfg(test)]
mod registry_tests;
mod servers;
#[cfg(test)]
mod tests;
mod voice;

use std::path::{Path, PathBuf};

use serde::Deserialize;
use zaun_community_engine::{AttachmentLimits, CreationPolicy};
use zaun_community_protocol::limits::{IN_FLIGHT_DEFAULT, IN_FLIGHT_MAX, IN_FLIGHT_MIN};

pub use bots::{BotsConfig, valid_host};
use creation::CreationMode;
pub use error::ConfigError;
pub use registry::{AutoUpdate, InstallPolicyName, RESERVED_NAMES, RegistryConfig};
pub use servers::render;
pub(crate) use voice::{IceCredentials, is_turn};
pub use voice::{TURN_CREDENTIAL_TTL_S, VoiceFile};

use crate::layout::Layout;
use crate::log::Level;

/// Connections a host accepts by default.
pub const DEFAULT_MAX_CONNECTIONS: usize = 1000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    data_dir: PathBuf,
    #[serde(default)]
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
    #[serde(default)]
    keys: RawKeys,
    #[serde(default)]
    attachments: RawAttachments,
    #[serde(default)]
    voice: voice::RawVoice,
    #[serde(default)]
    bots: bots::RawBots,
}

/// `[keys]`: where the host's key files are, when not in the data directory (a separate,
/// encrypted or read-only volume; `hosting.md`, "Data directory layout").
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawKeys {
    host_key_file: Option<PathBuf>,
    secret_key_file: Option<PathBuf>,
}

/// `[attachments]`: what members may upload (`hosting.md`, "Attachments").
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawAttachments {
    enabled: bool,
    max_file_mb: u64,
    community_quota_mb: u64,
    transfers: u64,
}

impl Default for RawAttachments {
    fn default() -> Self {
        let d = AttachmentLimits::default();
        Self {
            enabled: true,
            max_file_mb: d.max_bytes / MB,
            community_quota_mb: d.community_bytes / MB,
            transfers: d.transfers,
        }
    }
}

const MB: u64 = 1024 * 1024;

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
    /// SMP relays the host creates its queues on; empty means the official SimpleX servers,
    /// `simplex-client`'s presets (ADR-0015).
    pub smp_servers: Vec<String>,
    /// XFTP servers for attachments. None: the official ones when `smp_servers` is empty
    /// too, otherwise no file transfer (named SMP servers need named XFTP servers).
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
    /// `[keys] host_key_file`: the signing key (default `<data_dir>/host.key`).
    pub host_key_file: PathBuf,
    /// `[keys] secret_key_file`: the host secret (default `<data_dir>/secret.key`).
    pub secret_key_file: PathBuf,
    /// `--passphrase-file` on the command line: the store passphrase file, ahead of every
    /// other source ([`crate::passphrase::Passphrase::resolve`]). Never read from the file.
    pub passphrase_flag: Option<PathBuf>,
    /// Attachment limits (`[attachments]`); `None` when `enabled = false`.
    pub attachments: Option<AttachmentLimits>,
    /// Voice channels (`[voice]`); `None` when `enabled = false`.
    pub voice: Option<VoiceFile>,
    /// Bots (`[bots]`): the ceiling on every bot's grants.
    pub bots: BotsConfig,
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
        if !(1..=1_000_000).contains(&raw.max_connections) {
            return Err(ConfigError::Range("max_connections", "1..=1000000"));
        }
        if !(IN_FLIGHT_MIN..=IN_FLIGHT_MAX).contains(&raw.in_flight_window) {
            return Err(ConfigError::Range("in_flight_window", "32..=64"));
        }
        let creation = creation::policy(raw.community_creation, &raw.creation_allow_list)?;
        let a = &raw.attachments;
        if !(1..=1024).contains(&a.max_file_mb) {
            return Err(ConfigError::Range("attachments.max_file_mb", "1..=1024"));
        }
        if !(1..=1_048_576).contains(&a.community_quota_mb) {
            return Err(ConfigError::Range(
                "attachments.community_quota_mb",
                "1..=1048576",
            ));
        }
        // simplex-client runs at most 16 transfers at once; leave room for its own.
        if !(1..=12).contains(&a.transfers) {
            return Err(ConfigError::Range("attachments.transfers", "1..=12"));
        }
        let attachments = a.enabled.then(|| AttachmentLimits {
            max_bytes: a.max_file_mb * MB,
            community_bytes: a.community_quota_mb * MB,
            transfers: a.transfers,
            ..AttachmentLimits::default()
        });
        let voice = raw.voice.check()?;
        let bots = raw.bots.check()?;
        let layout = Layout::new(raw.data_dir.clone());
        Ok(Self {
            passphrase_file: raw
                .passphrase_file
                .unwrap_or_else(|| layout.passphrase_file()),
            host_key_file: raw.keys.host_key_file.unwrap_or_else(|| layout.host_key()),
            secret_key_file: raw
                .keys
                .secret_key_file
                .unwrap_or_else(|| layout.secret_key()),
            passphrase_flag: None,
            data_dir: raw.data_dir,
            smp_servers: raw.smp_servers,
            xftp_servers: raw.xftp_servers,
            max_connections: raw.max_connections,
            in_flight_window: raw.in_flight_window,
            creation,
            log_level: raw.log_level,
            attachments,
            voice,
            bots,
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
