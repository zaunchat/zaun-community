//! [`RegistryClient`]: reads a registry's files from its URL or its `mirror_dir`, and checks
//! them with the registry library (`integration.md` section 4, steps 2, 3, 5 and 7).

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use zaun_community_engine::clock::Clock;
use zaun_community_protocol::crypto::content_hash;
use zaun_registry::Diagnostic;
use zaun_registry::fetch::{Fetch, FetchPolicy};
use zaun_registry::signing::{
    FileSeenStore, VerifiedCatalog, verify_catalog_and_record, verify_history,
};
use zaun_registry::spec::limits::{
    CATALOG_BYTES_MAX, CONNECT_TIMEOUT_SECS, HISTORY_BYTES_MAX, PACKAGE_BYTES_MAX,
    PACKAGE_FETCH_TIMEOUT_SECS, REDIRECTS_MAX,
};
use zaun_registry::spec::{CatalogRelease, History, HostName, HttpsUrl, Sha3Hex};

use super::set::{Registries, Registry};

/// The longest `catalog.json.sig` read.
const SIGNATURE_MAX: u64 = zaun_registry::signing::SIGNATURE_TEXT_BYTES_MAX as u64;

/// Where a bare `https://` package may be redirected: the default release asset hosts.
const DEFAULT_REDIRECT_HOSTS: [&str; 2] = [
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// A diagnostic as one line for the operator: its stable code, what is wrong, then what to
/// do.
pub fn say(d: &Diagnostic) -> String {
    if d.hint.is_empty() {
        format!("{}: {}", d.code, d.message)
    } else {
        format!("{}: {} ({})", d.code, d.message, d.hint)
    }
}

/// Reads and verifies registry files.
pub struct RegistryClient {
    /// The registries in use.
    pub registries: Registries,
    fetch: Arc<dyn Fetch + Send + Sync>,
    seen: FileSeenStore,
    clock: Arc<dyn Clock>,
    /// Fetches go through a proxy, which resolves and connects: the address check is off.
    proxied: bool,
}

impl std::fmt::Debug for RegistryClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistryClient")
            .field("registries", &self.registries)
            .field("seen", &self.seen.path())
            .finish_non_exhaustive()
    }
}

impl RegistryClient {
    /// A client over `fetch`, keeping catalog serials in the file `seen`.
    pub fn new(
        registries: Registries,
        fetch: Arc<dyn Fetch + Send + Sync>,
        seen: &Path,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            registries,
            fetch,
            seen: FileSeenStore::new(seen),
            clock,
            proxied: false,
        }
    }

    /// The same client for a fetcher that goes through a proxy: no address is checked
    /// locally, because the proxy resolves the name and connects.
    #[must_use]
    pub const fn proxied(mut self) -> Self {
        self.proxied = true;
        self
    }

    /// Whether a fetch may reach non-public addresses: a private registry, or any fetch
    /// through a proxy (which resolves the name itself).
    const fn private_ok(&self, private: bool) -> bool {
        private || self.proxied
    }

    /// The clock's Unix time, seconds.
    #[must_use]
    pub fn now_secs(&self) -> u64 {
        self.clock.now_ms() / 1000
    }

    /// Fetches (or reads) `r`'s catalog and signature, verifies them with its pinned key and
    /// records the serial. An expired catalog is returned: the caller decides.
    ///
    /// # Errors
    /// What failed, naming the registry.
    pub fn catalog(&self, r: &Registry) -> Result<VerifiedCatalog, String> {
        let at = |e: String| format!("registry \"{}\": {e}", r.name);
        let url = r.url.as_str();
        let (bytes, sig) = match &r.mirror_dir {
            Some(dir) => (
                read_capped(&dir.join("catalog.json"), CATALOG_BYTES_MAX as u64).map_err(at)?,
                read_capped(&dir.join("catalog.json.sig"), SIGNATURE_MAX).map_err(at)?,
            ),
            None => {
                let host = r.url.host().parse::<HostName>().map_err(at)?;
                let small = |max| {
                    let p = FetchPolicy::small(host.clone(), vec![host.clone()], max);
                    if self.private_ok(r.private) {
                        p.allowing_private()
                    } else {
                        p
                    }
                };
                let get = |u: &str, max| {
                    self.fetch
                        .get(u, &small(max))
                        .map(|f| f.bytes)
                        .map_err(|d| at(say(&d)))
                };
                (
                    get(url, CATALOG_BYTES_MAX as u64)?,
                    get(&format!("{url}.sig"), SIGNATURE_MAX)?,
                )
            }
        };
        let sig = String::from_utf8(sig).map_err(|_| at("catalog.json.sig is not text".into()))?;
        let mut store = self.seen.clone();
        verify_catalog_and_record(&mut store, &r.key, &bytes, &sig, self.now_secs())
            .map_err(|d| at(say(&d)))
    }

    /// The verified history of `app_id`, which `catalog` lists.
    ///
    /// # Errors
    /// What failed.
    pub fn history(
        &self,
        r: &Registry,
        catalog: &VerifiedCatalog,
        app_id: &str,
    ) -> Result<History, String> {
        let at = |e: String| format!("registry \"{}\": {e}", r.name);
        let path = format!("history/{app_id}.json");
        let bytes = match &r.mirror_dir {
            Some(dir) => read_capped(&dir.join(&path), HISTORY_BYTES_MAX as u64).map_err(at)?,
            None => {
                let base = r.url.as_str().rsplit_once('/').map_or("", |(b, _)| b);
                let host = r.url.host().parse::<HostName>().map_err(at)?;
                let mut p = FetchPolicy::small(host.clone(), vec![host], HISTORY_BYTES_MAX as u64);
                p.allow_private = self.private_ok(r.private);
                self.fetch
                    .get(&format!("{base}/{path}"), &p)
                    .map_err(|d| at(say(&d)))?
                    .bytes
            }
        };
        verify_history(catalog, app_id, &bytes).map_err(|d| at(say(&d)))
    }

    /// Downloads (or reads) `release` of `app_id`, reading at most its `size`, and checks its
    /// size and `SHA3-256`.
    ///
    /// # Errors
    /// What failed.
    pub fn package(
        &self,
        r: &Registry,
        catalog: &VerifiedCatalog,
        app_id: &str,
        release: &CatalogRelease,
    ) -> Result<Vec<u8>, String> {
        let at = |e: String| format!("registry \"{}\": {e}", r.name);
        let max = release.size.min(PACKAGE_BYTES_MAX);
        let bytes = match &r.mirror_dir {
            Some(dir) => {
                let name = format!("packages/{app_id}-{}.zbot", release.version);
                read_capped(&dir.join(name), max).map_err(at)?
            }
            None => {
                let reg = &catalog.catalog.registry;
                // A private registry reaches private addresses only on its own catalog host;
                // packages it names on any other host must be public.
                let own = r.url.host();
                let internal = r.private
                    && reg
                        .artifact_hosts
                        .iter()
                        .chain(&reg.redirect_hosts)
                        .all(|h| h.as_str() == own);
                let p = package_policy(
                    &reg.artifact_hosts,
                    &reg.redirect_hosts,
                    max,
                    self.private_ok(internal),
                );
                self.fetch
                    .get(release.url.as_str(), &p)
                    .map_err(|d| at(say(&d)))?
                    .bytes
            }
        };
        let sha3 = Sha3Hex::from_bytes(&content_hash(&bytes));
        if bytes.len() as u64 != release.size || sha3 != release.sha3 {
            return Err(at(format!(
                "the package of {app_id} {} does not match the catalog's size and SHA3-256",
                release.version
            )));
        }
        Ok(bytes)
    }

    /// Downloads a package from a bare `https://` URL under the same rules: public addresses,
    /// at most 65 MiB, redirects only to the default release asset hosts.
    ///
    /// # Errors
    /// What failed.
    pub fn url_package(&self, url: &str) -> Result<Vec<u8>, String> {
        let parsed = HttpsUrl::try_from(url.to_owned()).map_err(|e| format!("{url}: {e}"))?;
        let host = parsed
            .host()
            .parse::<HostName>()
            .map_err(|e| format!("{url}: {e}"))?;
        let redirects = DEFAULT_REDIRECT_HOSTS
            .iter()
            .filter_map(|h| h.parse::<HostName>().ok())
            .collect();
        let mut p = package_policy(&[], &[], PACKAGE_BYTES_MAX, self.private_ok(false));
        p.hosts = vec![host];
        p.redirect_hosts = redirects;
        self.fetch
            .get(url, &p)
            .map(|f| f.bytes)
            .map_err(|d| say(&d))
    }
}

/// The download rules for a package: from `hosts`, redirected only to `redirects`.
fn package_policy(
    hosts: &[HostName],
    redirects: &[HostName],
    max: u64,
    private: bool,
) -> FetchPolicy {
    FetchPolicy {
        hosts: hosts.to_vec(),
        redirect_hosts: redirects.to_vec(),
        max_redirects: REDIRECTS_MAX,
        max_bytes: max,
        connect_timeout: Duration::from_secs(CONNECT_TIMEOUT_SECS),
        timeout: Duration::from_secs(PACKAGE_FETCH_TIMEOUT_SECS),
        allow_private: private,
    }
}

/// A file of at most `max` bytes.
fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > max {
        return Err(format!("{} is over {max} bytes", path.display()));
    }
    Ok(bytes)
}
