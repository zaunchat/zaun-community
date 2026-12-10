//! The configuration file as TOML gives it, before [`FileConfig::parse`](super::FileConfig::parse)
//! checks it.

use std::path::PathBuf;

use serde::Deserialize;
use zaun_community_engine::AttachmentLimits;
use zaun_community_protocol::limits::IN_FLIGHT_DEFAULT;

use super::creation::CreationMode;
use super::file::DEFAULT_MAX_CONNECTIONS;
use super::{bots, voice};
use crate::log::Level;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawConfig {
    pub(super) data_dir: PathBuf,
    #[serde(default)]
    pub(super) smp_servers: Vec<String>,
    #[serde(default)]
    pub(super) xftp_servers: Vec<String>,
    #[serde(default = "default_max_connections")]
    pub(super) max_connections: usize,
    #[serde(default = "default_in_flight")]
    pub(super) in_flight_window: u32,
    #[serde(default)]
    pub(super) community_creation: CreationMode,
    #[serde(default)]
    pub(super) creation_allow_list: Vec<String>,
    #[serde(default)]
    pub(super) log_level: Level,
    #[serde(default)]
    pub(super) passphrase_file: Option<PathBuf>,
    #[serde(default)]
    pub(super) keys: RawKeys,
    #[serde(default)]
    pub(super) attachments: RawAttachments,
    #[serde(default)]
    pub(super) voice: voice::RawVoice,
    #[serde(default)]
    pub(super) expressions: super::expressions::RawExpressions,
    #[serde(default)]
    pub(super) bots: bots::RawBots,
    #[serde(default)]
    pub(super) update: crate::update::config::RawUpdate,
    #[serde(default)]
    pub(super) limits: super::limits::RawLimits,
}

/// `[keys]`: where the host's key files are, when not in the data directory (a separate,
/// encrypted or read-only volume; `hosting.md`, "Data directory layout").
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawKeys {
    pub(super) host_key_file: Option<PathBuf>,
    pub(super) secret_key_file: Option<PathBuf>,
}

/// `[attachments]`: what members may upload (`hosting.md`, "Attachments").
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawAttachments {
    pub(super) enabled: bool,
    pub(super) max_file_mb: u64,
    pub(super) community_quota_mb: u64,
    pub(super) transfers: u64,
    /// Whether the host keeps files at all (`KEEP_FILES` uploads, `attachment.keep`).
    pub(super) keep: bool,
    /// How long the file servers keep a file, hours (48 for the official ones and
    /// `xftp-server`'s default): relay-only files are served for 2 hours less.
    pub(super) relay_hours: u64,
}

impl Default for RawAttachments {
    fn default() -> Self {
        let d = AttachmentLimits::default();
        Self {
            enabled: true,
            max_file_mb: d.max_bytes / MB,
            community_quota_mb: d.community_bytes / MB,
            transfers: d.transfers,
            keep: d.keep,
            relay_hours: 48,
        }
    }
}

pub(super) const MB: u64 = 1024 * 1024;

const fn default_max_connections() -> usize {
    DEFAULT_MAX_CONNECTIONS
}

const fn default_in_flight() -> u32 {
    IN_FLIGHT_DEFAULT
}
