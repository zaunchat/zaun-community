//! `[bots]` as written, and its checks.

use serde::Deserialize;

use super::BotsConfig;
use super::hosts::{valid_host, valid_proxy};
use crate::config::ConfigError;
use crate::config::registry::{self, AutoUpdate, InstallPolicyName, RawRegistry};

/// Bots per community, the protocol maximum (specification §12).
const BOTS_PER_COMMUNITY: usize = 50;

/// `[bots]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(in crate::config) struct RawBots {
    enabled: bool,
    allow_remote_install: bool,
    allow_unsigned: bool,
    max_bots: usize,
    allow_network: bool,
    network_allow_list: Vec<String>,
    local_network_allow_list: Vec<String>,
    max_memory_mb: u64,
    cpu_ms_per_call: u64,
    max_storage_mb: u64,
    allow_update_checks: bool,
    allow_voice: bool,
    voice_direct: bool,
    allow_dms: bool,
    review_timeout_ms: u64,
    http_proxy: Option<String>,
    http_timeout_secs: u64,
    media_open_timeout_secs: u64,
    http_requests_per_minute: u32,
    storage_writes_per_minute: u32,
    install_policy: InstallPolicyName,
    trusted_publishers: Vec<String>,
    auto_update: AutoUpdate,
    default_registries: bool,
    registry: Vec<RawRegistry>,
}

impl Default for RawBots {
    fn default() -> Self {
        let d = BotsConfig::default();
        Self {
            enabled: d.enabled,
            allow_remote_install: d.allow_remote_install,
            allow_unsigned: d.allow_unsigned,
            max_bots: d.max_bots,
            allow_network: d.allow_network,
            network_allow_list: d.network_allow_list,
            local_network_allow_list: d.local_network_allow_list,
            max_memory_mb: d.max_memory_mb,
            cpu_ms_per_call: d.cpu_ms_per_call,
            max_storage_mb: d.max_storage_mb,
            allow_update_checks: d.allow_update_checks,
            allow_voice: d.allow_voice,
            voice_direct: d.voice_direct,
            allow_dms: d.allow_dms,
            review_timeout_ms: d.review_timeout_ms,
            http_proxy: d.http_proxy,
            http_timeout_secs: d.http_timeout_secs,
            media_open_timeout_secs: d.media_open_timeout_secs,
            http_requests_per_minute: d.http_requests_per_minute,
            storage_writes_per_minute: d.storage_writes_per_minute,
            install_policy: d.install_policy,
            trusted_publishers: Vec::new(),
            auto_update: d.auto_update,
            default_registries: d.default_registries,
            registry: Vec::new(),
        }
    }
}

impl RawBots {
    /// The validated section.
    pub(in crate::config) fn check(self) -> Result<BotsConfig, ConfigError> {
        if !(1..=BOTS_PER_COMMUNITY).contains(&self.max_bots) {
            return Err(ConfigError::Range("bots.max_bots", "1..=50"));
        }
        if !(8..=4096).contains(&self.max_memory_mb) {
            return Err(ConfigError::Range("bots.max_memory_mb", "8..=4096"));
        }
        if !(10..=60_000).contains(&self.cpu_ms_per_call) {
            return Err(ConfigError::Range("bots.cpu_ms_per_call", "10..=60000"));
        }
        let (lo, hi) = zaun_community_protocol::limits::REVIEW_TIMEOUT_MS;
        if !(lo..=hi).contains(&self.review_timeout_ms) {
            return Err(ConfigError::Range("bots.review_timeout_ms", "100..=10000"));
        }
        if !(1..=1024).contains(&self.max_storage_mb) {
            return Err(ConfigError::Range("bots.max_storage_mb", "1..=1024"));
        }
        if !(1..=120).contains(&self.http_timeout_secs) {
            return Err(ConfigError::Range("bots.http_timeout_secs", "1..=120"));
        }
        if !(1..=60).contains(&self.media_open_timeout_secs) {
            return Err(ConfigError::Range("bots.media_open_timeout_secs", "1..=60"));
        }
        if !(1..=6_000).contains(&self.http_requests_per_minute) {
            return Err(ConfigError::Range(
                "bots.http_requests_per_minute",
                "1..=6000",
            ));
        }
        if !(1..=60_000).contains(&self.storage_writes_per_minute) {
            return Err(ConfigError::Range(
                "bots.storage_writes_per_minute",
                "1..=60000",
            ));
        }
        if self.network_allow_list.len() > 256 {
            return Err(ConfigError::Range(
                "bots.network_allow_list",
                "at most 256 entries",
            ));
        }
        if let Some(i) = self.network_allow_list.iter().position(|h| !valid_host(h)) {
            return Err(ConfigError::BadBotHost(i));
        }
        if self.local_network_allow_list.len() > 64 {
            return Err(ConfigError::Range(
                "bots.local_network_allow_list",
                "at most 64 entries",
            ));
        }
        if let Some(i) = self
            .local_network_allow_list
            .iter()
            .position(|a| !zaun_community_protocol::command::object::local_address_ok(a))
        {
            return Err(ConfigError::BadBotLocalAddress(i));
        }
        if self.http_proxy.as_deref().is_some_and(|p| !valid_proxy(p)) {
            return Err(ConfigError::BadBotProxy);
        }
        if self.auto_update == AutoUpdate::WithinGrants && !self.allow_update_checks {
            return Err(ConfigError::Needs(
                "bots.auto_update = \"within-grants\" needs bots.allow_update_checks = true",
            ));
        }
        let trusted_publishers = registry::publishers(&self.trusted_publishers)?;
        if self.install_policy == InstallPolicyName::Publishers && trusted_publishers.is_empty() {
            return Err(ConfigError::Needs(
                "bots.install_policy = \"publishers\" needs at least one bots.trusted_publishers key",
            ));
        }
        let registries = registry::registries(self.registry)?;
        Ok(BotsConfig {
            enabled: self.enabled,
            allow_remote_install: self.allow_remote_install,
            allow_unsigned: self.allow_unsigned,
            max_bots: self.max_bots,
            allow_network: self.allow_network,
            network_allow_list: self.network_allow_list,
            local_network_allow_list: self.local_network_allow_list,
            max_memory_mb: self.max_memory_mb,
            cpu_ms_per_call: self.cpu_ms_per_call,
            max_storage_mb: self.max_storage_mb,
            allow_update_checks: self.allow_update_checks,
            allow_voice: self.allow_voice,
            voice_direct: self.voice_direct,
            allow_dms: self.allow_dms,
            review_timeout_ms: self.review_timeout_ms,
            http_proxy: self.http_proxy,
            http_timeout_secs: self.http_timeout_secs,
            media_open_timeout_secs: self.media_open_timeout_secs,
            http_requests_per_minute: self.http_requests_per_minute,
            storage_writes_per_minute: self.storage_writes_per_minute,
            install_policy: self.install_policy,
            trusted_publishers,
            auto_update: self.auto_update,
            default_registries: self.default_registries,
            registries,
        })
    }
}
