//! `[bots]` as written, and its checks.

use serde::Deserialize;

use super::BotsConfig;
use super::hosts::{valid_host, valid_proxy};
use crate::config::ConfigError;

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
    http_proxy: Option<String>,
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
            http_proxy: d.http_proxy,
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
        if !(1..=1024).contains(&self.max_storage_mb) {
            return Err(ConfigError::Range("bots.max_storage_mb", "1..=1024"));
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
            http_proxy: self.http_proxy,
        })
    }
}
