//! The engine's grants and limits in the runtime's terms.

use zaun_bot_runtime::{Capabilities, Grants, Limits};
use zaun_community_engine::bot_policy::BotLoad;

/// The runtime's grants for `load`.
pub(super) fn grants(load: &BotLoad) -> Grants {
    let c = &load.grants.capabilities;
    Grants {
        permissions: load.grants.permissions.bits(),
        capabilities: Capabilities {
            message_content: c.message_content,
            members: c.members,
            presence: c.presence,
            timers: c.timers,
            attachments: c.attachments,
            storage_bytes: c.storage_bytes,
            network: c.network.clone(),
        },
    }
}

/// The runtime's limits for `load`.
pub(super) fn limits(load: &BotLoad) -> Limits {
    let mut limits = Limits::default();
    if let Some(m) = load.limits.memory_bytes {
        limits.memory_bytes = usize::try_from(m).unwrap_or(limits.memory_bytes);
    }
    if let Some(ms) = load.limits.cpu_ms {
        limits.cpu_ms_per_call = ms;
    }
    limits.storage_bytes = load.grants.capabilities.storage_bytes;
    limits
}

/// Whether the bot asked for events of `kind`; interactions always go.
pub(super) fn wants(load_events: &[String], kind: &str) -> bool {
    load_events.iter().any(|e| e == kind || e == "*")
}

/// The engine's ceiling from `[bots]`. With `allow_network` and an empty allow list any host
/// may be granted; with a list, only hosts written exactly as listed.
pub(crate) fn policy(
    c: &crate::config::BotsConfig,
) -> zaun_community_engine::bot_policy::BotPolicy {
    use zaun_community_engine::bot_policy::BotPolicy;
    use zaun_community_protocol::command::object::ManifestLimits;
    let mut p = BotPolicy {
        allow_remote_install: c.allow_remote_install,
        allow_unsigned: c.allow_unsigned,
        max_bots: c.max_bots,
        any_network: c.allow_network && c.network_allow_list.is_empty(),
        limits: ManifestLimits {
            memory_bytes: Some(c.max_memory_mb << 20),
            cpu_ms: u32::try_from(c.cpu_ms_per_call).ok(),
        },
        ..BotPolicy::default()
    };
    p.ceiling.capabilities.storage_bytes = c.max_storage_mb << 20;
    p.ceiling.capabilities.network = if c.allow_network {
        c.network_allow_list.clone()
    } else {
        Vec::new()
    };
    p
}
