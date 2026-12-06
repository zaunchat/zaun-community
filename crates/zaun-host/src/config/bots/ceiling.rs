//! [`BotsConfig`]: a validated `[bots]`, the ceiling on every bot's grants.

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
    /// Let the host fetch bots' `update_url` to look for updates.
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
    pub http_proxy: Option<String>,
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
        }
    }
}
