//! The bot card (§8.13), the runtime's load effect, and the events every member gets.

use std::sync::Arc;

use rusqlite::Connection;
use zaun_community_protocol::command::object::{BotCard, Manifest, ManifestLimits};

use crate::bot_policy::{
    BotEffect, BotLoad, BotPolicy, ComponentBytes, ConfigValues, VoiceKey, effective,
};
use crate::prelude::*;
use crate::repo::bots;
use crate::repo::bots::BotRow;
use crate::transport::Control;

/// The public card of `row`: `requested` only while an update waits for grants.
#[must_use]
pub(crate) fn card(row: &BotRow, policy: Option<&BotPolicy>) -> BotCard {
    card_for(row, policy, false)
}

/// The card as `owner` (the owner or the operator) sees it: `requested` is always the
/// manifest's full request (the waiting version's while one waits), so grants narrowed earlier
/// can be widened again. Grants are the effective ones, within the operator's ceiling.
#[must_use]
pub(crate) fn card_for(row: &BotRow, policy: Option<&BotPolicy>, owner: bool) -> BotCard {
    let grants = effective(policy, &row.grants);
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
        permissions: grants.permissions,
        capabilities: grants.capabilities,
        requested,
        events: manifest(row).map(|m| m.events).unwrap_or_default(),
        config: manifest(row).map(|m| m.config).unwrap_or_default(),
        installed_at: row.installed_at,
        installed_by: row.installed_by,
        updated_at: row.updated_at,
        granted_at: row.granted_at,
        source: row.source.clone(),
    }
}

/// The running version's manifest.
pub(crate) fn manifest(row: &BotRow) -> Option<Manifest> {
    row.manifest
        .as_deref()
        .and_then(|m| serde_json::from_str(m).ok())
}

/// What the bot receives as its configuration: every key the running manifest declares, with
/// the owner's value or else its default; keys with neither are left out.
///
/// # Errors
/// SQLite errors.
pub(crate) fn config_values(
    tx: &Connection,
    c: CommunityId,
    row: &BotRow,
) -> rusqlite::Result<Vec<(String, String)>> {
    let Some(m) = manifest(row) else {
        return Ok(Vec::new());
    };
    let set = bots::config(tx, c, row.bot_id)?;
    Ok(m.config
        .into_iter()
        .filter_map(|(k, d)| set.get(&k).cloned().or(d.default).map(|v| (k, v)))
        .collect())
}

/// Drops the values of keys the running manifest no longer declares (after an update).
///
/// # Errors
/// SQLite errors.
pub(crate) fn prune_config(tx: &Connection, c: CommunityId, row: &BotRow) -> rusqlite::Result<()> {
    let declared = manifest(row).map(|m| m.config).unwrap_or_default();
    let keys: Vec<&str> = declared.keys().map(String::as_str).collect();
    bots::retain_config(tx, c, row.bot_id, &keys)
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

/// `Control::Bot(Load)` for a hosted bot that runs, from its stored package, with its
/// effective grants (within the operator's ceiling as it is now).
///
/// The stored package is verified again as at install, under the host's current
/// `allow_unsigned`, and must be the one the row names (its `SHA3-256`, its publisher and its
/// manifest): a row from a migration bundle, or a host database changed behind the engine's
/// back, never runs a package this host would not install.
///
/// # Errors
/// `INVALID_SIGNATURE{object:"bot_package"}` for an unsigned package the host no longer
/// allows, or a signature that fails; `INTERNAL` for a missing package or one that does not
/// match its row; SQLite errors.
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
    let p = crate::service::bots::package::verify(bytes, policy.allow_unsigned).map_err(
        |e| match e {
            ServiceError::Reply(r)
                if r.code == ErrorBody::invalid_signature("bot_package").code =>
            {
                ServiceError::Reply(r)
            }
            other => {
                ServiceError::Internal(format!("stored bot package fails its checks: {other:?}"))
            }
        },
    )?;
    if p.sha3 != sha3
        || p.publisher != row.publisher
        || p.manifest.app_id != row.app_id
        || row.manifest.as_deref() != Some(p.manifest_json.as_str())
    {
        return Err(ServiceError::Internal(
            "stored bot package does not match its bot".into(),
        ));
    }
    let grants = policy.cap(&row.grants);
    let voice_key = if grants.capabilities.voice {
        bots::secret(tx, c, row.bot_id)?.map(|k| VoiceKey(Arc::new(k)))
    } else {
        None
    };
    let parsed = zaun_community_protocol::signed::parse_package(&p.bytes)
        .map_err(|e| ServiceError::Internal(e.to_string()))?;
    Ok(Some(Control::Bot(BotEffect::Load(Box::new(BotLoad {
        community: c,
        bot_id: row.bot_id,
        member_id: row.member_id,
        app_id: row.app_id.clone(),
        component: ComponentBytes(Arc::from(parsed.component)),
        grants,
        limits: limits(p.manifest.limits, policy),
        events: p.manifest.events,
        voice_key,
        config: ConfigValues(config_values(tx, c, row)?),
        member_head: crate::repo::counters::member(tx, c, row.member_id)?.head,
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
