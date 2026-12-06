//! `[bots]` (`hosting.md`, "Configuration"; ADR-0019): the operator's ceiling on what any bot
//! may be granted. The owner can grant a bot less, never more.

use serde::Deserialize;
use zaun_community_protocol::ids::PublisherId;

use super::ConfigError;
use super::registry::{self, AutoUpdate, InstallPolicyName, RawRegistry, RegistryConfig};

/// Bots per community, the protocol maximum (specification §12).
const BOTS_PER_COMMUNITY: usize = 50;

/// `[bots]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawBots {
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
            http_proxy: d.http_proxy,
            install_policy: d.install_policy,
            trusted_publishers: Vec::new(),
            auto_update: d.auto_update,
            default_registries: d.default_registries,
            registry: Vec::new(),
        }
    }
}

/// A validated `[bots]`: limits every bot of this host stays within.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotsConfig {
    /// False: no bot runs, and `bot.*` over the protocol is `UNSUPPORTED_FEATURE`.
    pub enabled: bool,
    /// The community owner may install and update bots over the protocol (not only the
    /// operator). Off by default: a bot is code this host runs, beside every community it
    /// serves, so the operator opts in.
    pub allow_remote_install: bool,
    /// Development only: accept packages without a publisher signature.
    pub allow_unsigned: bool,
    /// Bots per community (≤ 50).
    pub max_bots: usize,
    /// Whether any bot may be granted network access at all.
    pub allow_network: bool,
    /// When non-empty, every granted network host must match one of these.
    pub network_allow_list: Vec<String>,
    /// `host:port` addresses next to this host (a media server on 127.0.0.1, say) bots may be
    /// granted (`local_network`), over http or https and at private addresses. Empty: none.
    pub local_network_allow_list: Vec<String>,
    /// Memory per bot instance, MiB.
    pub max_memory_mb: u64,
    /// CPU time per handler call, ms.
    pub cpu_ms_per_call: u64,
    /// Key-value storage per bot, MiB.
    pub max_storage_mb: u64,
    /// Let the host fetch registry catalogs once a day to look for updates and advisories.
    pub allow_update_checks: bool,
    /// Whether any bot may be granted `voice`: join voice channels and play audio (ADR-0020).
    /// Media goes through this host's TURN relay, end-to-end encrypted like a member's.
    pub allow_voice: bool,
    /// Let bots' voice media go straight to listeners when `[voice]` has no TURN relay. That
    /// shows this host's IP address to everyone in the channel, so it is off: without it, bots
    /// need a `turn:` server in `[voice] ice_servers`.
    pub voice_direct: bool,
    /// Whether any bot may be granted direct messages with members (specification §8.15).
    pub allow_dms: bool,
    /// Route bot requests through this proxy (`socks5h://` or `http://`, no credentials).
    /// Registry fetches use it too.
    pub http_proxy: Option<String>,
    /// Which packages may be installed and updated to.
    pub install_policy: InstallPolicyName,
    /// Publisher key ids `install_policy = "publishers"` lets in.
    pub trusted_publishers: Vec<PublisherId>,
    /// Apply updates found by the update check (needs `allow_update_checks`).
    pub auto_update: AutoUpdate,
    /// Use the built-in official and community registries.
    pub default_registries: bool,
    /// `[[bots.registry]]`: registries the operator added.
    pub registries: Vec<RegistryConfig>,
}

impl Default for BotsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_remote_install: false,
            allow_unsigned: false,
            max_bots: 20,
            allow_network: false,
            network_allow_list: Vec::new(),
            local_network_allow_list: Vec::new(),
            max_memory_mb: 64,
            cpu_ms_per_call: 500,
            max_storage_mb: 64,
            allow_update_checks: false,
            allow_voice: true,
            voice_direct: false,
            allow_dms: true,
            http_proxy: None,
            install_policy: InstallPolicyName::Any,
            trusted_publishers: Vec::new(),
            auto_update: AutoUpdate::Off,
            default_registries: true,
            registries: Vec::new(),
        }
    }
}

/// A DNS name in lower case, optionally with one leading `*.` label: `api.example.org`,
/// `*.example.org`.
#[must_use]
pub fn valid_host(host: &str) -> bool {
    let name = host.strip_prefix("*.").unwrap_or(host);
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    name.len() <= 253 && name.contains('.') && name.split('.').all(label)
}

fn valid_proxy(url: &str) -> bool {
    let Some(rest) = ["socks5h://", "http://"]
        .iter()
        .find_map(|s| url.strip_prefix(s))
    else {
        return false;
    };
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    !authority.is_empty()
        && !authority.contains(['@', '/', '?', '#'])
        && authority.bytes().all(|b| b.is_ascii_graphic())
}

impl RawBots {
    /// The validated section.
    pub(super) fn check(self) -> Result<BotsConfig, ConfigError> {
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
            http_proxy: self.http_proxy,
            install_policy: self.install_policy,
            trusted_publishers,
            auto_update: self.auto_update,
            default_registries: self.default_registries,
            registries,
        })
    }
}
