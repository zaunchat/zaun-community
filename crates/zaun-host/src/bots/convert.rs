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
            voice: c.voice,
            dms: c.dms,
            storage_bytes: c.storage_bytes,
            network: c.network.clone(),
            local_network: c.local_network.clone(),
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

/// Whether the bot gets events of `kind`: its manifest names the type, its group or `*`, and
/// its capabilities allow it (specification §8.13). Interactions always go.
pub(super) fn wants(
    events: &[String],
    caps: &zaun_community_protocol::command::object::Capabilities,
    kind: &str,
) -> bool {
    zaun_community_protocol::command::object::bot_events::wants(events, caps, kind)
}

/// The first event a bot gets once its connection is up: who and where it is.
pub(super) fn ready(
    bot: zaun_community_protocol::ids::BotId,
    conn: &super::conn::BotConn,
) -> String {
    serde_json::json!({
        "type": "bot.ready",
        "body": {
            "bot_id": bot,
            "member_id": conn.member,
            "community_id": conn.community,
        },
    })
    .to_string()
}

/// The engine's ceiling from `[bots]`. With `allow_network` and an empty allow list any host
/// may be granted; with a list, only hosts written exactly as listed.
pub(crate) fn policy(
    c: &crate::config::BotsConfig,
) -> zaun_community_engine::bot_policy::BotPolicy {
    use crate::config::InstallPolicyName;
    use zaun_community_engine::bot_policy::{BotPolicy, InstallPolicy};
    use zaun_community_protocol::command::object::ManifestLimits;
    let install = match c.install_policy {
        InstallPolicyName::Any => InstallPolicy::Any,
        InstallPolicyName::Registries => InstallPolicy::Registries,
        InstallPolicyName::Publishers => InstallPolicy::Publishers(c.trusted_publishers.clone()),
    };
    let mut p = BotPolicy {
        install,
        allow_remote_install: c.allow_remote_install,
        allow_unsigned: c.allow_unsigned,
        max_bots: c.max_bots,
        any_network: c.allow_network && c.network_allow_list.is_empty(),
        review_timeout_ms: c.review_timeout_ms,
        limits: ManifestLimits {
            memory_bytes: Some(c.max_memory_mb << 20),
            cpu_ms: u32::try_from(c.cpu_ms_per_call).ok(),
        },
        ..BotPolicy::default()
    };
    p.ceiling.capabilities.storage_bytes = c.max_storage_mb << 20;
    p.ceiling.capabilities.voice = c.allow_voice;
    p.ceiling.capabilities.dms = c.allow_dms;
    p.ceiling
        .capabilities
        .local_network
        .clone_from(&c.local_network_allow_list);
    p.ceiling.capabilities.network = if c.allow_network {
        c.network_allow_list.clone()
    } else {
        Vec::new()
    };
    p
}
