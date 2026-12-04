//! Bot registries (`integration.md`): the built-in and configured registries, resolving
//! installs and updates through their signed catalogs, the badge source of app installs, the
//! update check and search.
//!
//! Every check is the `zaun-registry` library's: catalog and history verification, the seen
//! store, the download rules and permission deltas. This module only picks registries,
//! releases and files, and turns the library's diagnostics into messages for the operator.
//!
//! Three rules hold everywhere: nothing updates by itself unless the operator turned on
//! `auto_update`; a registry never disables or removes an installed bot; Official and
//! Community come only from a built-in key.

mod builtin;
pub mod check;
mod client;
mod offline;
mod proxy;
pub mod release;
pub mod resolve;
pub mod search;
mod set;
#[cfg(test)]
pub(crate) mod test_kit;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::Arc;

pub use builtin::{BuiltinKeys, COMMUNITY_URL, OFFICIAL_URL, TEST_KEYS_VAR};
pub use client::{RegistryClient, say};
pub use offline::OfflineSources;
pub use set::{Registries, Registry, kind};

use crate::config::BotsConfig;
use crate::error::HostError;
use crate::log::Logger;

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
/// `http_proxy` when set. Through a proxy no name is looked up locally, and the
/// private-address check is off: the proxy connects, so only the host lists apply.
#[must_use]
pub fn network_client(
    registries: Registries,
    proxy: Option<&str>,
    seen: &Path,
    clock: Arc<dyn zaun_community_engine::clock::Clock>,
) -> RegistryClient {
    match proxy {
        Some(p) => {
            let fetch = proxy::Proxied(zaun_registry::fetch::HttpFetch::with_proxy(p));
            RegistryClient::new(registries, Arc::new(fetch), seen, clock).proxied()
        }
        None => {
            let fetch = zaun_registry::fetch::HttpFetch::new();
            RegistryClient::new(registries, Arc::new(fetch), seen, clock)
        }
    }
}
