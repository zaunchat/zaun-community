//! Bot manifests, grants and the public bot card (specification §8.13).

mod capabilities;
mod card;
mod check;
pub mod events;
mod grants;
mod manifest;
mod source;

pub use capabilities::{Capabilities, host_covers, host_matches};
pub use card::{BotCard, BotKind, BotState};
pub use check::{config_key_ok, host_pattern_ok, local_address_ok};
pub use grants::Grants;
pub use manifest::{ConfigKey, Manifest, ManifestLimits};
pub use source::{BotSource, SourceKind};
