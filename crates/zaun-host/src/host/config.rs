//! What a [`Host`](crate::Host) needs to start, for the daemon and the embedded host alike.

use std::path::PathBuf;

use zaun_community_engine::{AttachmentLimits, CreationPolicy, VoiceConfig};
use zaun_community_protocol::crypto::SecretKey;

use super::engine::voice_config;
use crate::config::{BotsConfig, DEFAULT_MAX_CONNECTIONS, FileConfig};
use crate::log::Level;
use crate::prelude::*;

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
    /// The host secret file (`secret.key`, default `<data_dir>/secret.key`): loaded at
    /// start, made on the first start when missing. Invitation secrets and the sealing key
    /// of secrets at rest derive from it, never from [`HostConfig::host_key`].
    pub secret_key_file: PathBuf,
    /// The `simplex-client` store passphrase.
    pub passphrase: Passphrase,
    /// SMP relays. Empty means the official SimpleX servers: `simplex-client` falls back to
    /// its presets when no SMP relay is named (ADR-0015).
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
    /// Attachment limits; `None` turns attachments off. They are on only when the SimpleX
    /// client has file servers too ([`HostConfig::file_servers`]).
    pub attachments: Option<AttachmentLimits>,
    /// Voice channels; `None` turns them off. `Debug` redacts TURN credentials.
    pub voice: Option<VoiceConfig>,
    /// The TURN credentials file (`[voice] ice_credentials_file`), re-read whenever
    /// `voice.join` hands ICE servers out so a rewritten file needs no restart. `None` hands
    /// out `voice`'s servers as they are.
    pub ice_credentials_file: Option<PathBuf>,
    /// The TURN shared-secret file (`[voice] turn_secret_file`): each `voice.join` gets
    /// credentials of its own, valid [`HostConfig::turn_credential_ttl_s`]. Never set with
    /// [`HostConfig::ice_credentials_file`].
    pub turn_secret_file: Option<PathBuf>,
    /// How long minted TURN credentials last, in seconds.
    pub turn_credential_ttl_s: u64,
    /// Bots (`[bots]`): the ceiling on every bot's grants.
    pub bots: BotsConfig,
    /// Custom emoji and stickers; `None` turns them off.
    pub expressions: Option<zaun_community_engine::expression_store::ExpressionLimits>,
    /// Rate limits (`[limits]`, specification §12).
    pub limits: crate::config::LimitsConfig,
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
            secret_key_file: data_dir.join("secret.key"),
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
            attachments: Some(AttachmentLimits::default()),
            voice: Some(VoiceConfig::default()),
            ice_credentials_file: None,
            turn_secret_file: None,
            turn_credential_ttl_s: crate::config::TURN_CREDENTIAL_TTL_S,
            bots: BotsConfig::default(),
            expressions: Some(zaun_community_engine::expression_store::ExpressionLimits::default()),
            limits: crate::config::LimitsConfig::default(),
        }
    }

    /// The daemon's configuration: the host key from `[keys] host_key_file`, the passphrase
    /// as [`Passphrase::resolve`] finds it.
    ///
    /// # Errors
    /// [`HostError`] when the key or the passphrase is missing or unsafe.
    pub fn from_file(file: &FileConfig) -> Result<Self, HostError> {
        let layout = file.layout();
        let (key, passphrase) = crate::keys::secrets::load(file)?;
        let mut config = Self::new(
            file.data_dir.clone(),
            key,
            passphrase,
            file.smp_servers.clone(),
        );
        config.simplex_dir = layout.simplex_dir();
        config.secret_key_file.clone_from(&file.secret_key_file);
        config.xftp_servers.clone_from(&file.xftp_servers);
        config.max_connections = file.max_connections;
        config.in_flight_window = file.in_flight_window;
        config.creation = file.creation.clone();
        config.log_level = file.log_level;
        config.attachments = file.attachments;
        config.voice = file.voice.as_ref().map(voice_config).transpose()?;
        config.ice_credentials_file = file
            .voice
            .as_ref()
            .and_then(|v| v.ice_credentials_file.clone());
        if let Some(v) = &file.voice {
            config.turn_secret_file.clone_from(&v.turn_secret_file);
            config.turn_credential_ttl_s = v.turn_credential_ttl_s;
        }
        config.bots = file.bots.clone();
        config.expressions = file.expressions;
        config.limits = file.limits.clone();
        Ok(config)
    }
}
