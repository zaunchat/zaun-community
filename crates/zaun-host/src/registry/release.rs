//! Picking a release from a verified catalog and refusing what the host must not install
//! (`integration.md` section 4, steps 4 to 6 and 8).

use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::signed::{
    SUPPORTED_WORLDS, compare_versions, host_runs, parse_package, verify_package,
};
use zaun_registry::signing::VerifiedCatalog;
use zaun_registry::spec::{AppId, CatalogBot, CatalogRelease, Channel, KeyId, Sha3Hex, Version};

/// The advisories of `catalog` that cover `version` of `app_id` and are not withdrawn, as
/// `ID (severity): summary` lines.
#[must_use]
pub fn advisories(catalog: &VerifiedCatalog, app_id: &AppId, version: &Version) -> Vec<String> {
    catalog
        .catalog
        .advisories
        .iter()
        .filter(|a| a.withdrawn.is_none())
        .filter(|a| a.affected.iter().any(|x| x.covers(app_id, version)))
        .map(|a| {
            let severity = serde_json::to_value(a.severity)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            format!("{} ({severity}): {}", a.id, a.summary)
        })
        .collect()
}

/// Whether `key` is in the catalog's `revoked_keys`.
#[must_use]
pub fn revoked(catalog: &VerifiedCatalog, key: &KeyId) -> bool {
    catalog.catalog.revoked_keys.iter().any(|k| k.id == *key)
}

/// The bot `app_id` in the catalog.
#[must_use]
pub fn bot<'c>(catalog: &'c VerifiedCatalog, app_id: &str) -> Option<&'c CatalogBot> {
    catalog
        .catalog
        .bots
        .iter()
        .find(|b| b.app_id.as_str() == app_id)
}

/// The newest release of `bot` to install: the pre-release when asked for and newer, else
/// the stable one.
#[must_use]
pub fn newest(bot: &CatalogBot, prerelease: bool) -> Option<&CatalogRelease> {
    let pre = bot.latest.prerelease.as_ref().filter(|_| prerelease);
    pre.or(bot.latest.stable.as_ref())
}

/// Whether this host runs the world `r` is built for.
#[must_use]
pub fn runs(r: &CatalogRelease) -> bool {
    host_runs(r.world.as_str())
}

/// Why `r` cannot run here: the world it needs and the worlds this host runs (ADR-0021).
#[must_use]
pub fn too_new(app_id: &str, r: &CatalogRelease) -> String {
    let first = SUPPORTED_WORLDS.first().copied().unwrap_or_default();
    let last = SUPPORTED_WORLDS.last().copied().unwrap_or_default();
    let last = last.strip_prefix("zaun:bot/bot@").unwrap_or(last);
    format!(
        "{app_id} {} is built for {}; this host runs {first} to {last}: it needs a newer zaun-host",
        r.version, r.world
    )
}

/// The newest of `releases` this host may install without asking (ADR-0021): built for a
/// world it runs, not yanked, not signed by a revoked key, stable unless `prerelease`, and
/// higher than `above` when given. For when the newest release needs a newer host.
#[must_use]
pub fn newest_runnable<'r>(
    catalog: &VerifiedCatalog,
    releases: &'r [CatalogRelease],
    prerelease: bool,
    above: Option<&str>,
) -> Option<&'r CatalogRelease> {
    releases
        .iter()
        .filter(|r| runs(r) && r.yanked.is_none() && !revoked(catalog, &r.key))
        .filter(|r| prerelease || r.channel == Channel::Stable)
        .filter(|r| {
            above.is_none_or(|v| {
                compare_versions(r.version.as_str(), v) == Some(std::cmp::Ordering::Greater)
            })
        })
        .max_by(|a, b| a.version.precedence(&b.version))
}

/// Refuses a release the host must not run: a revoked key, a world this host does not run,
/// manifest members it does not know, or a yank that was not named and confirmed.
///
/// # Errors
/// Why, for the operator.
pub fn refuse(
    catalog: &VerifiedCatalog,
    app_id: &str,
    r: &CatalogRelease,
    yank_confirmed: bool,
) -> Result<(), String> {
    let at = format!("{app_id} {}", r.version);
    if revoked(catalog, &r.key) {
        return Err(format!(
            "{at} is signed by a key the registry revoked; it cannot be installed"
        ));
    }
    if !runs(r) {
        return Err(too_new(app_id, r));
    }
    let unknown = r.manifest.unknown_members();
    if !unknown.is_empty() {
        return Err(format!(
            "{at} asks for {} this host does not know; update the host first",
            unknown.join(", ")
        ));
    }
    if let (Some(why), false) = (&r.yanked, yank_confirmed) {
        return Err(format!(
            "{at} was yanked ({why}); name the version and confirm to install it anyway"
        ));
    }
    Ok(())
}

/// Checks downloaded `bytes` as the host would install them (unsigned refused), and that the
/// header's app id, version, hashes and signing key are the release's. The manifest JSON the
/// catalog carries must also be the package's own: the update check and the automatic round
/// read permission changes from it, so a catalog may not describe a package differently.
///
/// # Errors
/// What does not match.
pub fn matches(bytes: &[u8], app_id: &str, r: &CatalogRelease) -> Result<(), String> {
    let v = parse_package(bytes)
        .and_then(|p| verify_package(p, false))
        .map_err(|e| format!("the package is not valid: {e}"))?;
    let same = v.header.app_id == app_id
        && v.header.version == r.version.as_str()
        && Sha3Hex::from_bytes(&v.header_hash) == r.header_hash
        && Sha3Hex::from_bytes(&v.header.manifest_sha3) == r.manifest_sha3
        && v.publisher.map(KeyId) == Some(r.key)
        && Sha3Hex::from_bytes(&content_hash(bytes)) == r.sha3
        && serde_json::from_slice::<serde_json::Value>(&v.manifest)
            .ok()
            .as_ref()
            == Some(r.manifest.json());
    if same {
        Ok(())
    } else {
        Err(format!(
            "the package of {app_id} {} does not match its catalog release",
            r.version
        ))
    }
}
