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
mod load;
mod offline;
pub mod release;
pub mod resolve;
pub mod search;
mod set;
#[cfg(test)]
pub(crate) mod test_kit;
#[cfg(test)]
mod tests;

pub use builtin::{BuiltinKeys, COMMUNITY_URL, OFFICIAL_URL, TEST_KEYS_VAR};
pub use client::{RegistryClient, say};
pub use load::{load, network_client};
pub use offline::OfflineSources;
pub use set::{Registries, Registry, kind};
