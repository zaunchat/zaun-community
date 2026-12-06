//! `[[bots.registry]]` and the registry settings of `[bots]` (`integration.md` section 2).

use std::collections::HashSet;
use std::path::PathBuf;

use serde::Deserialize;
use zaun_community_protocol::ids::PublisherId;
use zaun_registry::keys::public_key_from_b64;
use zaun_registry::spec::{HttpsUrl, RegistryKey};

use crate::config::ConfigError;

/// Names kept for the built-in registries.
pub const RESERVED_NAMES: [&str; 2] = ["official", "community"];

/// Which packages the operator lets in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallPolicyName {
    /// Any package that passes the host's checks.
    #[default]
    Any,
    /// Only packages listed in a verified catalog of a configured registry.
    Registries,
    /// Only packages signed by a key in `trusted_publishers`.
    Publishers,
}

/// Whether the host applies updates it finds by itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub enum AutoUpdate {
    /// Never.
    #[default]
    #[serde(rename = "off")]
    Off,
    /// Releases that ask for nothing beyond the bot's grants run; the others wait for the
    /// owner in `pending_approval`.
    #[serde(rename = "within-grants")]
    WithinGrants,
}

/// One `[[bots.registry]]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawRegistry {
    name: String,
    url: String,
    key: String,
    #[serde(default)]
    mirror_dir: Option<PathBuf>,
    #[serde(default)]
    private: bool,
}

/// A configured registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryConfig {
    /// How the CLI and the log name it: `[a-z0-9-]`, 1–64.
    pub name: String,
    /// Its `catalog_url`.
    pub url: HttpsUrl,
    /// The pinned registry key; its id is the registry id.
    pub key: RegistryKey,
    /// Read the registry from this directory instead of the network.
    pub mirror_dir: Option<PathBuf>,
    /// Fetches may reach private and loopback addresses.
    pub private: bool,
}

fn name_ok(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Checks the `[[bots.registry]]` entries: names, https URLs, keys, no duplicates.
pub(super) fn registries(raw: Vec<RawRegistry>) -> Result<Vec<RegistryConfig>, ConfigError> {
    let mut names = HashSet::new();
    let mut keys = HashSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for (index, r) in raw.into_iter().enumerate() {
        let bad = |why| ConfigError::BadRegistry { index, why };
        if !name_ok(&r.name) {
            return Err(bad("name must be 1-64 of a-z, 0-9 and -"));
        }
        if RESERVED_NAMES.contains(&r.name.as_str()) {
            return Err(bad(
                "official and community are the built-in registries' names",
            ));
        }
        let url = HttpsUrl::try_from(r.url).map_err(|_| bad("url must be an https:// URL"))?;
        let key = public_key_from_b64(&r.key)
            .map(RegistryKey)
            .map_err(|_| bad("key must be the registry's public key, base64url"))?;
        if !names.insert(r.name.clone()) {
            return Err(bad("two registries have this name"));
        }
        if !keys.insert(key.id()) {
            return Err(bad("two registries have this key"));
        }
        if r.mirror_dir.as_ref().is_some_and(|d| !d.is_absolute()) {
            return Err(bad("mirror_dir must be an absolute path"));
        }
        out.push(RegistryConfig {
            name: r.name,
            url,
            key,
            mirror_dir: r.mirror_dir,
            private: r.private,
        });
    }
    Ok(out)
}

/// The trusted publisher key ids.
pub(super) fn publishers(raw: &[String]) -> Result<Vec<PublisherId>, ConfigError> {
    raw.iter()
        .enumerate()
        .map(|(i, p)| PublisherId::from_b64(p).map_err(|_| ConfigError::BadPublisher(i)))
        .collect()
}
