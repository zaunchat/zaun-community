//! The badge source of an app install (`integration.md` section 5, "Installs from the app"):
//! the catalog an app sent, verified offline against the configured registry keys. The host
//! fetches nothing here.

use std::path::Path;

use zaun_community_engine::bot_source::{PackageFacts, SourceFiles, SourceVerifier};
use zaun_community_protocol::command::object::BotSource;
use zaun_registry::signing::{FileSeenStore, verify_catalog_and_record, verify_history};
use zaun_registry::spec::{CatalogRelease, KeyId, Sha3Hex};

use super::client::say;
use super::release;
use super::set::Registries;
use crate::log::Logger;

/// Verifies app-sent sources with the configured registry keys and the host's seen store.
#[derive(Debug)]
pub struct OfflineSources {
    registries: Registries,
    seen: FileSeenStore,
    log: Option<Logger>,
}

impl OfflineSources {
    /// A verifier over `registries`, recording serials in the file `seen`; why a source was
    /// `direct` goes to `log`.
    #[must_use]
    pub fn new(registries: Registries, seen: &Path, log: Option<Logger>) -> Self {
        Self {
            registries,
            seen: FileSeenStore::new(seen),
            log,
        }
    }

    fn decide(
        &self,
        files: SourceFiles<'_>,
        p: &PackageFacts,
        now_ms: u64,
    ) -> Result<BotSource, String> {
        // `registry.id` only selects the key; nothing is trusted before the signature. Only
        // that field is read: the rest of the unverified bytes is skipped, not kept.
        let hint = serde_json::from_slice::<Hint>(files.catalog)
            .ok()
            .and_then(|h| h.registry.id.parse::<KeyId>().ok())
            .ok_or("the catalog names no registry id")?;
        let r = self
            .registries
            .by_id(&hint)
            .ok_or_else(|| format!("registry {hint} is not configured on this host"))?;
        let mut store = self.seen.clone();
        let catalog = verify_catalog_and_record(
            &mut store,
            &r.key,
            files.catalog,
            files.signature,
            now_ms / 1000,
        )
        .map_err(|d| say(&d))?;
        catalog.installable().map_err(|d| say(&d))?;
        let bot = release::bot(&catalog, &p.app_id)
            .ok_or_else(|| format!("registry \"{}\" does not list {}", r.name, p.app_id))?;
        let sha3 = Sha3Hex::from_bytes(&p.sha3);
        let latest = [&bot.latest.stable, &bot.latest.prerelease];
        let listed = latest
            .into_iter()
            .flatten()
            .find(|x| x.sha3 == sha3)
            .cloned();
        let found = match (listed, files.history) {
            (Some(x), _) => Some(x),
            (None, Some(h)) => verify_history(&catalog, &p.app_id, h)
                .map_err(|d| say(&d))?
                .releases
                .into_iter()
                .find(|x| x.sha3 == sha3),
            (None, None) => None,
        };
        let rel = found.ok_or_else(|| {
            format!(
                "registry \"{}\" does not list this package of {}",
                r.name, p.app_id
            )
        })?;
        if !same(&rel, p) {
            return Err("the listed release does not match the package's header".to_owned());
        }
        if release::revoked(&catalog, &rel.key) {
            return Err("the release's key is revoked".to_owned());
        }
        if let Some(why) = &rel.yanked
            && let Some(log) = self.log
        {
            log.warn(format_args!(
                "{} {} was yanked: {why}",
                p.app_id, rel.version
            ));
        }
        Ok(self.registries.source(r))
    }
}

/// The one field read from a catalog before its signature is checked.
#[derive(serde::Deserialize)]
struct Hint {
    registry: HintRegistry,
}

#[derive(serde::Deserialize)]
struct HintRegistry {
    id: String,
}

/// Whether the release names exactly this package.
fn same(r: &CatalogRelease, p: &PackageFacts) -> bool {
    r.version.as_str() == p.version
        && r.size == p.size
        && r.header_hash == Sha3Hex::from_bytes(&p.header_hash)
        && r.manifest_sha3 == Sha3Hex::from_bytes(&p.manifest_sha3)
        && p.publisher.map(KeyId) == Some(r.key)
}

impl SourceVerifier for OfflineSources {
    fn verify(&self, files: SourceFiles<'_>, package: &PackageFacts, now_ms: u64) -> BotSource {
        match self.decide(files, package, now_ms) {
            Ok(source) => source,
            Err(why) => {
                if let Some(log) = self.log {
                    log.info(format_args!(
                        "{}: the source an app sent did not verify, so it is direct: {why}",
                        package.app_id
                    ));
                }
                BotSource::direct()
            }
        }
    }
}
