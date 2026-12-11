//! [`BotsConfig`]: a validated `[bots]`, the ceiling on every bot's grants.

use zaun_community_protocol::ids::PublisherId;

use crate::config::registry::{AutoUpdate, InstallPolicyName, RegistryConfig};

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
    /// How long one review bot has for its verdict on a held post or edit, ms (100-10 000;
    /// specification §8.13 "Review"). Past it the community's `review_failure` decides.
    pub review_timeout_ms: u64,
    /// Route bot requests through this proxy (`socks5h://` or `http://`, no credentials).
    /// Registry fetches use it too.
    pub http_proxy: Option<String>,
    /// Longest one `http.fetch` of a bot may take, seconds (1-120, default 10). A bot may ask
    /// for less, never more. A handler call that fetches gets this plus 20 s of wall time.
    pub http_timeout_secs: u64,
    /// How long voice playback waits for a media URL to connect and send its response
    /// headers, seconds (1-60, default 10), for the first request and every range re-open.
    /// The audio itself then flows at the server's pace.
    pub media_open_timeout_secs: u64,
    /// HTTP requests one bot may make per minute, refilled evenly (1-6 000, default 120); a
    /// bot the owner lets post faster (`BYPASS_SLOWMODE`) gets `[limits] bot_boost_pct` of it.
    pub http_requests_per_minute: u32,
    /// Storage writes one bot may make per minute, refilled evenly (1-60 000, default 600),
    /// scaled alike.
    pub storage_writes_per_minute: u32,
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
            review_timeout_ms: zaun_community_protocol::limits::REVIEW_TIMEOUT_DEFAULT_MS,
            http_proxy: None,
            http_timeout_secs: 10,
            media_open_timeout_secs: 10,
            http_requests_per_minute: zaun_bot_runtime::limits::HTTP_PER_MINUTE,
            storage_writes_per_minute: zaun_bot_runtime::limits::STORAGE_WRITES_PER_MINUTE,
            install_policy: InstallPolicyName::Any,
            trusted_publishers: Vec::new(),
            auto_update: AutoUpdate::Off,
            default_registries: true,
            registries: Vec::new(),
        }
    }
}
