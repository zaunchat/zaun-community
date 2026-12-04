//! The bot card (§8.13), the runtime's load effect, and the events every member gets.

use std::sync::Arc;

use rusqlite::Connection;
use zaun_community_protocol::command::object::{BotCard, Manifest, ManifestLimits};
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::signed::parse_package;

use crate::bot_policy::{BotEffect, BotLoad, BotPolicy, ComponentBytes, VoiceKey};
use crate::repo::bots::{self, BotRow};
use crate::service::ServiceError;
use crate::transport::Control;

/// The public card of `row`: `requested` only while an update waits for grants.
#[must_use]
pub(crate) fn card(row: &BotRow) -> BotCard {
    card_for(row, false)
}

/// The card as `owner` (the owner or the operator) sees it: `requested` is always the
/// manifest's full request (the waiting version's while one waits), so grants narrowed earlier
/// can be widened again.
#[must_use]
pub(crate) fn card_for(row: &BotRow, owner: bool) -> BotCard {
    let pending = row
        .pending_manifest
        .as_deref()
        .and_then(|m| serde_json::from_str::<Manifest>(m).ok())
        .map(|m| m.request());
    let requested = if owner {
        pending.or_else(|| manifest(row).map(|m| m.request()))
    } else {
        pending
    };
    BotCard {
        bot_id: row.bot_id,
        member_id: row.member_id,
        app_id: row.app_id.clone(),
        name: row.name.clone(),
        description: row.description.clone(),
        version: row.version.clone(),
        publisher: row.publisher,
        signed: row.signed,
        kind: row.kind,
        state: row.state,
        permissions: row.grants.permissions,
        capabilities: row.grants.capabilities.clone(),
        requested,
        events: manifest(row).map(|m| m.events).unwrap_or_default(),
        installed_at: row.installed_at,
        installed_by: row.installed_by,
        updated_at: row.updated_at,
        granted_at: row.granted_at,
    }
}

/// The running version's manifest.
pub(crate) fn manifest(row: &BotRow) -> Option<Manifest> {
    row.manifest
        .as_deref()
        .and_then(|m| serde_json::from_str(m).ok())
}

/// The manifest's limits capped by the operator's.
fn limits(asked: Option<ManifestLimits>, policy: &BotPolicy) -> ManifestLimits {
    let asked = asked.unwrap_or_default();
    let cap = |a: Option<u64>, p: Option<u64>| match (a, p) {
        (Some(a), Some(p)) => Some(a.min(p)),
        (a, p) => a.or(p),
    };
    ManifestLimits {
        memory_bytes: cap(asked.memory_bytes, policy.limits.memory_bytes),
        cpu_ms: cap(
            asked.cpu_ms.map(u64::from),
            policy.limits.cpu_ms.map(u64::from),
        )
        .and_then(|v| u32::try_from(v).ok()),
    }
}

/// `Control::Bot(Load)` for a hosted bot that runs, from its stored package.
///
/// # Errors
/// SQLite errors; a stored package that no longer parses is `INTERNAL`.
pub(crate) fn load_effect(
    tx: &Connection,
    c: CommunityId,
    row: &BotRow,
    policy: &BotPolicy,
) -> Result<Option<Control>, ServiceError> {
    let (true, Some(sha3)) = (bots::runs(row), row.package_sha3) else {
        return Ok(None);
    };
    let bytes = bots::package(tx, c, sha3)?
        .ok_or_else(|| ServiceError::Internal("bot package missing".into()))?;
    let parsed = parse_package(&bytes).map_err(|e| ServiceError::Internal(e.to_string()))?;
    let m = manifest(row);
    let voice_key = if row.grants.capabilities.voice {
        bots::secret(tx, c, row.bot_id)?.map(|k| VoiceKey(Arc::new(k)))
    } else {
        None
    };
    Ok(Some(Control::Bot(BotEffect::Load(Box::new(BotLoad {
        community: c,
        bot_id: row.bot_id,
        member_id: row.member_id,
        app_id: row.app_id.clone(),
        component: ComponentBytes(Arc::from(parsed.component)),
        grants: row.grants.clone(),
        limits: limits(m.as_ref().and_then(|m| m.limits), policy),
        events: m.map(|m| m.events).unwrap_or_default(),
        voice_key,
    })))))
}

/// `Control::Bot(Unload)` and the close of the bot's local connection.
#[must_use]
pub(crate) fn unload_effects(row: &BotRow) -> Vec<Control> {
    vec![
        Control::Bot(BotEffect::Unload { bot_id: row.bot_id }),
        Control::Close(crate::transport::TransportRef(crate::bot_policy::bot_ref(
            row.bot_id,
        ))),
    ]
}
