//! Picking a release from a verified catalog and refusing what the host must not install
//! (`integration.md` section 4, steps 4 to 6 and 8).

use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::signed::{SUPPORTED_WORLDS, parse_package, verify_package};
use zaun_registry::signing::VerifiedCatalog;
use zaun_registry::spec::{AppId, CatalogBot, CatalogRelease, KeyId, Sha3Hex, Version};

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
    if !SUPPORTED_WORLDS.contains(&r.world.as_str()) {
        return Err(format!(
            "{at} is built for {}; this host runs {}",
            r.world,
            SUPPORTED_WORLDS.join(" and ")
        ));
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
