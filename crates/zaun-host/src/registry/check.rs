//! The update check (`integration.md` section 2, "Update checks"): per installed bot, a newer
//! release with what it asks beyond the bot's grants, the advisories that cover the installed
//! version, a yank of it and a revoked key. It reports; it changes nothing.

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::Serialize;
use zaun_community_engine::HostedBot;
use zaun_community_engine::bot_policy::BotPolicy;
use zaun_community_protocol::command::object::{Grants, Manifest};
use zaun_community_protocol::signed::compare_versions;
use zaun_registry::delta::capability_flags;
use zaun_registry::signing::VerifiedCatalog;
use zaun_registry::spec::{AppId, CatalogRelease, KeyId, Version};

use super::client::{RegistryClient, say};
use super::release;
use super::resolve::update_registry;

/// What the check found for one bot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BotReport {
    /// The community, base64url.
    pub community: String,
    /// The bot, base64url.
    pub bot_id: String,
    /// Its app id.
    pub app_id: String,
    /// The running version.
    pub version: String,
    /// The registry it updates from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// A newer release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<Available>,
    /// Advisories covering the running version.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub advisories: Vec<String>,
    /// Why the running version was yanked (known only when the history was read).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yanked: Option<String>,
    /// The key that signed the running version is revoked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub revoked_key: bool,
    /// Anything else the operator should know (an expired catalog, a fetch that failed, an
    /// `update_url` that is not a configured registry).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A newer release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Available {
    /// Its version.
    pub version: String,
    /// What it asks beyond the bot's current grants; empty: it runs at once when applied.
    pub beyond_grants: Vec<String>,
    /// Signed by a new key: it needs a new install.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub key_changed: bool,
    /// Advisories covering it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub advisories: Vec<String>,
    /// The release itself, for applying it.
    #[serde(skip)]
    pub release: Option<CatalogRelease>,
}

/// What `request` asks beyond `grants`, by name; it is judged within the operator's ceiling,
/// as the engine does: what this host never grants is not waited for.
#[must_use]
pub fn beyond(policy: &BotPolicy, grants: &Grants, request: &Grants) -> Vec<String> {
    let need = policy.cap(request);
    let (g, n) = (&grants.capabilities, &need.capabilities);
    let mut out: Vec<String> = need
        .permissions
        .difference(grants.permissions)
        .iter_names()
        .map(|(name, _)| name.to_owned())
        .collect();
    let have = capability_flags(g);
    out.extend(
        capability_flags(n)
            .difference(&have)
            .filter_map(|f| serde_json::to_value(f).ok()?.as_str().map(str::to_owned)),
    );
    out.extend(
        n.network
            .iter()
            .filter(|h| !g.network.contains(h))
            .map(|h| format!("network:{h}")),
    );
    out.extend(
        n.local_network
            .iter()
            .filter(|h| !g.local_network.contains(h))
            .map(|h| format!("local_network:{h}")),
    );
    if n.storage_bytes > g.storage_bytes {
        out.push(format!("storage:{} MiB", n.storage_bytes.div_ceil(1 << 20)));
    }
    out
}

/// Checks every bot in `bots`. Each registry's catalog is fetched once; with `history`,
/// the bots' history files are read too, to find yanks of their running versions.
pub fn check(
    client: &RegistryClient,
    policy: &BotPolicy,
    bots: &[HostedBot],
    history: bool,
) -> Vec<BotReport> {
    let mut catalogs: HashMap<KeyId, Result<VerifiedCatalog, String>> = HashMap::new();
    bots.iter()
        .map(|bot| {
            let mut out = BotReport {
                community: bot.community.to_b64(),
                bot_id: bot.card.bot_id.to_b64(),
                app_id: bot.card.app_id.clone(),
                version: bot.card.version.clone(),
                ..BotReport::default()
            };
            let r = match update_registry(client, bot) {
                Ok(r) => r,
                Err(why) => {
                    out.notes.push(why);
                    return out;
                }
            };
            out.registry = Some(r.name.clone());
            let catalog = catalogs.entry(r.id).or_insert_with(|| client.catalog(r));
            match catalog {
                Ok(c) => one(client, policy, r, c, bot, history, &mut out),
                Err(e) => out.notes.push(e.clone()),
            }
            out
        })
        .collect()
}

fn one(
    client: &RegistryClient,
    policy: &BotPolicy,
    r: &super::Registry,
    c: &VerifiedCatalog,
    bot: &HostedBot,
    history: bool,
    out: &mut BotReport,
) {
    if let Err(d) = c.installable() {
        out.notes.push(say(&d));
    }
    let card = &bot.card;
    let (Ok(app), Ok(version)) = (
        card.app_id.parse::<AppId>(),
        card.version.parse::<Version>(),
    ) else {
        return;
    };
    out.advisories = release::advisories(c, &app, &version);
    out.revoked_key = card
        .publisher
        .is_some_and(|p| release::revoked(c, &KeyId(p)));
    if history && release::bot(c, &card.app_id).is_some() {
        match client.history(r, c, &card.app_id) {
            Ok(h) => {
                out.yanked = h
                    .releases
                    .into_iter()
                    .find(|x| x.version == version)
                    .and_then(|x| x.yanked.map(|y| y.to_string()));
            }
            Err(e) => out.notes.push(e),
        }
    }
    let pre = card.version.contains('-');
    let Some(newest) = release::bot(c, &card.app_id).and_then(|b| release::newest(b, pre)) else {
        return;
    };
    if compare_versions(newest.version.as_str(), &card.version) != Some(Ordering::Greater) {
        return;
    }
    // A newer release built for a world this host does not run is no update here; an older
    // one it runs may be (ADR-0021).
    let older;
    let rel = if release::runs(newest) {
        newest
    } else {
        out.notes.push(release::too_new(&card.app_id, newest));
        let releases = match client.history(r, c, &card.app_id) {
            Ok(h) => h.releases,
            Err(e) => {
                out.notes.push(e);
                return;
            }
        };
        older = release::newest_runnable(c, &releases, pre, Some(&card.version)).cloned();
        match &older {
            Some(o) => o,
            None => return,
        }
    };
    let grants = Grants {
        permissions: card.permissions,
        capabilities: card.capabilities.clone(),
    };
    let request = Manifest::request(rel.manifest.manifest());
    out.update = Some(Available {
        version: rel.version.to_string(),
        beyond_grants: beyond(policy, &grants, &request),
        key_changed: rel.key_changed,
        advisories: release::advisories(c, &app, &rel.version),
        release: Some(rel.clone()),
    });
}
