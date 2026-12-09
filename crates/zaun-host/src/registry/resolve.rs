//! Resolving an install or an update through a registry (`integration.md` section 4).

use std::cmp::Ordering;

use zaun_community_engine::HostedBot;
use zaun_community_protocol::command::object::BotSource;
use zaun_community_protocol::signed::compare_versions;
use zaun_registry::signing::VerifiedCatalog;
use zaun_registry::spec::{CatalogRelease, KeyId, Version};

use super::client::{RegistryClient, say};
use super::release;
use super::set::Registry;

/// What the operator asked to install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Want {
    /// The app id.
    pub app_id: String,
    /// A named version; `None`: the newest.
    pub version: Option<String>,
    /// `--registry`.
    pub registry: Option<String>,
    /// `--prerelease`.
    pub prerelease: bool,
    /// The operator confirmed a yanked version.
    pub yank_confirmed: bool,
}

/// A release the host may install, downloaded and checked.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The registry's name.
    pub registry: String,
    /// The source to record.
    pub source: BotSource,
    /// The release.
    pub release: CatalogRelease,
    /// The package bytes.
    pub package: Vec<u8>,
    /// Advisories that cover the release.
    pub advisories: Vec<String>,
    /// What the operator should know: a newer release this host cannot run was passed over.
    pub notes: Vec<String>,
}

/// The one registry that lists `want.app_id` (or the one named), with its verified catalog.
fn registry_for<'c>(
    client: &'c RegistryClient,
    want: &Want,
) -> Result<(&'c Registry, VerifiedCatalog), String> {
    if let Some(name) = &want.registry {
        let r = client.registries.by_name(name)?;
        let c = client.catalog(r)?;
        if release::bot(&c, &want.app_id).is_none() {
            return Err(format!("registry \"{name}\" does not list {}", want.app_id));
        }
        return Ok((r, c));
    }
    let mut found = Vec::new();
    let mut notes: Vec<String> = client.registries.notes().to_vec();
    for r in client.registries.list() {
        match client.catalog(r) {
            Ok(c) if release::bot(&c, &want.app_id).is_some() => found.push((r, c)),
            Ok(_) => {}
            Err(e) => notes.push(e),
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => {
            let mut msg = format!("no configured registry lists {}", want.app_id);
            for n in notes {
                msg.push_str("; ");
                msg.push_str(&n);
            }
            Err(msg)
        }
        _ => {
            let names: Vec<&str> = found.iter().map(|(r, _)| r.name.as_str()).collect();
            Err(format!(
                "{} is listed by {}; pick one with --registry",
                want.app_id,
                names.join(" and ")
            ))
        }
    }
}

/// The release `version` of `app_id`: from `latest`, else from the verified history.
fn named(
    client: &RegistryClient,
    r: &Registry,
    catalog: &VerifiedCatalog,
    app_id: &str,
    version: &str,
) -> Result<CatalogRelease, String> {
    let v: Version = version
        .parse()
        .map_err(|e| format!("{version:?} is not a version: {e}"))?;
    let bot = release::bot(catalog, app_id).ok_or_else(|| format!("{app_id} is not listed"))?;
    let latest = [&bot.latest.stable, &bot.latest.prerelease];
    if let Some(r) = latest.into_iter().flatten().find(|x| x.version == v) {
        return Ok(r.clone());
    }
    client
        .history(r, catalog, app_id)?
        .releases
        .into_iter()
        .find(|x| x.version == v)
        .ok_or_else(|| format!("registry \"{}\" has no {app_id} {version}", r.name))
}

/// Resolves an install: registry, catalog (refused when expired), release, refusals,
/// download, digest and header. `cached` is a package downloaded earlier, used when its
/// `SHA3-256` is the release's.
///
/// # Errors
/// The first step that fails, for the operator.
pub fn install(
    client: &RegistryClient,
    want: &Want,
    cached: Option<&[u8]>,
) -> Result<Resolved, String> {
    let (r, catalog) = registry_for(client, want)?;
    catalog.installable().map_err(|d| say(&d))?;
    let mut notes = Vec::new();
    let rel = match &want.version {
        Some(v) => named(client, r, &catalog, &want.app_id, v)?,
        None => {
            let newest = release::bot(&catalog, &want.app_id)
                .and_then(|b| release::newest(b, want.prerelease))
                .cloned()
                .ok_or_else(|| format!("{} has no release to install", want.app_id))?;
            let (rel, note) = runnable(
                client,
                r,
                &catalog,
                &want.app_id,
                newest,
                want.prerelease,
                None,
            )?;
            notes.extend(note);
            rel
        }
    };
    let confirmed = want.yank_confirmed && want.version.is_some();
    release::refuse(&catalog, &want.app_id, &rel, confirmed)?;
    let mut got = finish(client, r, &catalog, &want.app_id, rel, cached)?;
    got.notes = notes;
    Ok(got)
}

/// `newest` when this host runs its world; else the newest release from the verified
/// history that it runs (higher than `above`), with a note naming what was passed over
/// (ADR-0021). Refused, before any download, when there is none.
fn runnable(
    client: &RegistryClient,
    r: &Registry,
    catalog: &VerifiedCatalog,
    app_id: &str,
    newest: CatalogRelease,
    prerelease: bool,
    above: Option<&str>,
) -> Result<(CatalogRelease, Option<String>), String> {
    if release::runs(&newest) {
        return Ok((newest, None));
    }
    let history = client.history(r, catalog, app_id)?;
    match release::newest_runnable(catalog, &history.releases, prerelease, above) {
        Some(older) => {
            let note = format!(
                "{}; using {}",
                release::too_new(app_id, &newest),
                older.version
            );
            Ok((older.clone(), Some(note)))
        }
        None => Err(format!(
            "{}, and no other release of it runs here",
            release::too_new(app_id, &newest)
        )),
    }
}

/// Downloads and checks `rel`, then builds the answer.
fn finish(
    client: &RegistryClient,
    r: &Registry,
    catalog: &VerifiedCatalog,
    app_id: &str,
    rel: CatalogRelease,
    cached: Option<&[u8]>,
) -> Result<Resolved, String> {
    let sha3 = |b: &[u8]| {
        zaun_registry::spec::Sha3Hex::from_bytes(&zaun_community_protocol::crypto::content_hash(b))
    };
    let package = match cached.filter(|b| sha3(b) == rel.sha3) {
        Some(b) => b.to_vec(),
        None => client.package(r, catalog, app_id, &rel)?,
    };
    release::matches(&package, app_id, &rel)?;
    let app = rel
        .manifest
        .manifest()
        .app_id
        .parse()
        .map_err(|e: String| e)?;
    Ok(Resolved {
        registry: r.name.clone(),
        source: client.registries.source(r),
        advisories: release::advisories(catalog, &app, &rel.version),
        notes: Vec::new(),
        release: rel,
        package,
    })
}

/// The registry an installed bot updates from: the one it was installed from, else the one
/// whose catalog URL its `update_url` names.
///
/// # Errors
/// Neither applies.
pub fn update_registry<'c>(
    client: &'c RegistryClient,
    bot: &HostedBot,
) -> Result<&'c Registry, String> {
    let from = bot.card.source.as_ref().and_then(|s| s.registry_id);
    if let Some(r) = from.and_then(|id| client.registries.by_id(&KeyId(id))) {
        return Ok(r);
    }
    if let Some(r) = bot
        .update_url
        .as_deref()
        .and_then(|u| client.registries.by_url(u))
    {
        return Ok(r);
    }
    Err(match &bot.update_url {
        Some(u) => format!(
            "{} did not come from a configured registry, and its update_url {u} is not one; give a file or URL",
            bot.card.app_id
        ),
        None => format!(
            "{} did not come from a configured registry; give a file or URL",
            bot.card.app_id
        ),
    })
}

/// Resolves an update of `bot`: the newest release (a pre-release only when one runs now),
/// strictly higher, by the same publisher key, without a key change.
///
/// # Errors
/// Why there is no update to apply.
pub fn update(client: &RegistryClient, bot: &HostedBot) -> Result<Resolved, String> {
    let app_id = bot.card.app_id.as_str();
    let r = update_registry(client, bot)?;
    let catalog = client.catalog(r)?;
    catalog.installable().map_err(|d| say(&d))?;
    let pre = bot.card.version.contains('-');
    let newest = release::bot(&catalog, app_id)
        .and_then(|b| release::newest(b, pre))
        .cloned()
        .ok_or_else(|| format!("registry \"{}\" does not list {app_id}", r.name))?;
    if compare_versions(newest.version.as_str(), &bot.card.version) != Some(Ordering::Greater) {
        return Err(format!("{app_id} {} is up to date", bot.card.version));
    }
    let installed = Some(bot.card.version.as_str());
    let (rel, note) = runnable(client, r, &catalog, app_id, newest, pre, installed)?;
    if rel.key_changed {
        return Err(format!(
            "{app_id} {} is signed by a new key; it needs a new install, not an update",
            rel.version
        ));
    }
    if bot.card.publisher.map(KeyId) != Some(rel.key) {
        return Err(format!(
            "{app_id} {} is signed by another key than the installed version",
            rel.version
        ));
    }
    release::refuse(&catalog, app_id, &rel, false)?;
    let mut got = finish(client, r, &catalog, app_id, rel, None)?;
    got.notes.extend(note);
    Ok(got)
}
