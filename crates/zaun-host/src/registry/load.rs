//! [`load`] and [`network_client`]: the registries of `[bots]` and a client over https.

use std::path::Path;
use std::sync::Arc;

use crate::config::BotsConfig;
use crate::error::HostError;
use crate::log::Logger;
use crate::registry::builtin::BuiltinKeys;
use crate::registry::client::RegistryClient;
use crate::registry::set::Registries;

/// The registries of `[bots]` with this build's built-in keys. Logs each registry's name and
/// key id, every skipped built-in registry, and the test-keys warning.
///
/// # Errors
/// [`HostError::Invalid`] when the test keys (feature `test-registry-keys`) cannot be read.
pub fn load(config: &BotsConfig, log: Logger) -> Result<Registries, HostError> {
    let (builtin, warning) = BuiltinKeys::compiled().map_err(|e| {
        log.error(format_args!("{e}"));
        HostError::Invalid("the test registry keys cannot be read")
    })?;
    if let Some(w) = warning {
        log.warn(format_args!("{w}"));
    }
    let registries = Registries::new(config, builtin);
    for r in registries.list() {
        log.info(format_args!("registry \"{}\" key {}", r.name, r.id));
    }
    for note in registries.notes() {
        log.info(format_args!("{note}"));
    }
    Ok(registries)
}

/// A client that downloads over https with the registry download rules, through
/// `http_proxy` when set. Through a proxy the library looks no name up locally and checks
/// no address (`Fetch::via_proxy`): the proxy connects, so only the host lists apply.
#[must_use]
pub fn network_client(
    registries: Registries,
    proxy: Option<&str>,
    seen: &Path,
    clock: Arc<dyn zaun_community_engine::clock::Clock>,
) -> RegistryClient {
    let fetch = proxy.map_or_else(
        zaun_registry::fetch::HttpFetch::new,
        zaun_registry::fetch::HttpFetch::with_proxy,
    );
    RegistryClient::new(registries, Arc::new(fetch), seen, clock)
}
