//! The operator's TOML configuration (`hosting.md`, "Configuration").
//!
//! The file holds **no secrets**: unknown keys (`passphrase`, `key`, …) are refused, server
//! addresses carrying a password are refused, and error messages never echo values.

mod bots;
#[cfg(test)]
mod bots_tests;
mod creation;
mod error;
mod expressions;
mod file;
mod limits;
mod raw;
mod registry;
#[cfg(test)]
mod registry_tests;
mod servers;
#[cfg(test)]
mod tests;
mod voice;

pub use bots::{BotsConfig, valid_host};
pub use error::ConfigError;
pub(crate) use file::check_servers;
pub use file::{DEFAULT_MAX_CONNECTIONS, FileConfig};
pub use limits::LimitsConfig;
pub use registry::{AutoUpdate, InstallPolicyName, RESERVED_NAMES, RegistryConfig};
pub use servers::render;
pub(crate) use voice::{IceCredentials, is_turn};
pub use voice::{TURN_CREDENTIAL_TTL_S, VoiceFile};
