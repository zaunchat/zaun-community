//! [`FileConfig`]: the validated configuration file.

use std::path::{Path, PathBuf};

use zaun_community_engine::{AttachmentLimits, CreationPolicy};
use zaun_community_protocol::limits::{IN_FLIGHT_MAX, IN_FLIGHT_MIN};

use super::raw::{MB, RawConfig};
use super::{BotsConfig, ConfigError, VoiceFile, creation, servers};
use crate::layout::Layout;
use crate::log::Level;

/// Connections a host accepts by default.
pub const DEFAULT_MAX_CONNECTIONS: usize = 1000;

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
    /// other source ([`crate::keys::passphrase::Passphrase::resolve`]). Never read from the file.
    pub passphrase_flag: Option<PathBuf>,
    /// Attachment limits (`[attachments]`); `None` when `enabled = false`.
    pub attachments: Option<AttachmentLimits>,
    /// Voice channels (`[voice]`); `None` when `enabled = false`.
    pub voice: Option<VoiceFile>,
    /// Custom emoji and stickers (`[expressions]`); `None` when `enabled = false`.
    pub expressions: Option<zaun_community_engine::expression_store::ExpressionLimits>,
    /// Bots (`[bots]`): the ceiling on every bot's grants.
    pub bots: BotsConfig,
    /// Self-update (`[update]`, ADR-0021).
    pub update: crate::update::UpdateConfig,
    /// Rate limits (`[limits]`, specification §12).
    pub limits: super::LimitsConfig,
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
        if !(3..=720).contains(&a.relay_hours) {
            return Err(ConfigError::Range("attachments.relay_hours", "3..=720"));
        }
        let attachments = a.enabled.then(|| AttachmentLimits {
            max_bytes: a.max_file_mb * MB,
            community_bytes: a.community_quota_mb * MB,
            transfers: a.transfers,
            keep: a.keep,
            // Readers handed the file in the servers' last 2 hours could not fetch it.
            relay_ttl_ms: (a.relay_hours - 2) * 3_600_000,
            ..AttachmentLimits::default()
        });
        let voice = raw.voice.check()?;
        let expressions = raw.expressions.check()?;
        let bots = raw.bots.check()?;
        let update = raw.update.check()?;
        let limits = raw.limits.check()?;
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
            expressions,
            bots,
            update,
            limits,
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
