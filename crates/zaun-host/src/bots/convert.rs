//! The engine's grants and limits in the runtime's terms.

use std::time::Duration;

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

/// Wall time a handler call gets beyond one fetch at the operator's ceiling: with the default
/// 10 s ceiling, the runtime's own 30 s.
const WALL_PAST_FETCH_MS: u64 = 20_000;

/// A bot's runtime budgets (`[bots] http_requests_per_minute`, `storage_writes_per_minute`)
/// and the share a bot the owner lets post faster gets of them (`[limits] bot_boost_pct`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BotBudgets {
    /// HTTP requests per minute.
    pub http_per_minute: u32,
    /// Storage writes per minute.
    pub storage_writes_per_minute: u32,
    /// Percent of both for a bot whose role holds `BYPASS_SLOWMODE` (or `ADMINISTRATOR`).
    pub boost_pct: u16,
}

impl Default for BotBudgets {
    fn default() -> Self {
        Self {
            http_per_minute: zaun_bot_runtime::limits::HTTP_PER_MINUTE,
            storage_writes_per_minute: zaun_bot_runtime::limits::STORAGE_WRITES_PER_MINUTE,
            boost_pct: zaun_community_engine::AbuseConfig::default().bot_boost_pct,
        }
    }
}

/// Whether the owner (or a bot manager) let the bot of `load` post faster: its managed role
/// holds `BYPASS_SLOWMODE`, or `ADMINISTRATOR`. The engine scales its per-bot budgets alike.
fn boosted(load: &BotLoad) -> bool {
    use zaun_community_protocol::bits::Permissions as P;
    load.grants
        .permissions
        .intersects(P::BYPASS_SLOWMODE | P::ADMINISTRATOR)
}

/// `n` scaled to `pct` percent, at least 1.
fn scaled(n: u32, pct: u16) -> u32 {
    let v = u64::from(n) * u64::from(pct) / 100;
    u32::try_from(v).unwrap_or(u32::MAX).max(1)
}

/// The runtime's limits for `load`. A call's wall time covers at least one fetch that takes
/// the whole `http_timeout` (`[bots] http_timeout_secs`), and 20 s besides. Its HTTP and
/// storage-write budgets are `budgets`, scaled up for a bot the owner lets post faster.
pub(super) fn limits(load: &BotLoad, http_timeout: Duration, budgets: BotBudgets) -> Limits {
    let mut limits = Limits::default();
    let pct = if boosted(load) {
        budgets.boost_pct
    } else {
        100
    };
    limits.http_per_minute = scaled(budgets.http_per_minute, pct);
    limits.storage_writes_per_minute = scaled(budgets.storage_writes_per_minute, pct);
    limits.wall_ms_per_call = wall_ms(limits.wall_ms_per_call, http_timeout);
    if let Some(m) = load.limits.memory_bytes {
        limits.memory_bytes = usize::try_from(m).unwrap_or(limits.memory_bytes);
    }
    if let Some(ms) = load.limits.cpu_ms {
        limits.cpu_ms_per_call = ms;
    }
    limits.storage_bytes = load.grants.capabilities.storage_bytes;
    limits
}

/// `wall_ms`, raised to one fetch at `http_timeout` plus [`WALL_PAST_FETCH_MS`].
fn wall_ms(wall_ms: u32, http_timeout: Duration) -> u32 {
    let fetch = u64::try_from(http_timeout.as_millis())
        .unwrap_or(u64::MAX)
        .saturating_add(WALL_PAST_FETCH_MS);
    wall_ms.max(u32::try_from(fetch).unwrap_or(u32::MAX))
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use zaun_bot_runtime::Limits;

    use super::{BotBudgets, scaled, wall_ms};

    #[test]
    fn a_raised_fetch_ceiling_raises_the_wall_time_and_the_default_keeps_it() {
        let d = Limits::default().wall_ms_per_call;
        assert_eq!(wall_ms(d, Duration::from_secs(10)), d);
        assert_eq!(d, 30_000);
        assert_eq!(wall_ms(d, Duration::from_secs(1)), d);
        assert_eq!(wall_ms(d, Duration::from_secs(120)), 140_000);
    }

    #[test]
    fn budgets_default_to_the_runtimes_and_scale_up_never_to_zero() {
        let b = BotBudgets::default();
        assert_eq!((b.http_per_minute, b.storage_writes_per_minute), (120, 600));
        assert_eq!(b.boost_pct, 400);
        assert_eq!(scaled(120, 400), 480);
        assert_eq!(scaled(1, 10), 1);
    }
}
