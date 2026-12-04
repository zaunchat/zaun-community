//! [`Registries`]: the built-in and configured registries, and the kind each key gives.

use std::path::PathBuf;

use zaun_community_protocol::command::object::{BotSource, SourceKind};
use zaun_registry::spec::{HttpsUrl, KeyId, RegistryKey};

use super::builtin::{self, BuiltinKeys};
use crate::config::BotsConfig;

/// One registry the host uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registry {
    /// The operator's name for it (`official`, `community`, or a configured name).
    pub name: String,
    /// Its catalog URL.
    pub url: HttpsUrl,
    /// The pinned key.
    pub key: RegistryKey,
    /// The registry id: the key's id.
    pub id: KeyId,
    /// Read it from this directory instead of the network.
    pub mirror_dir: Option<PathBuf>,
    /// Fetches may reach non-public addresses.
    pub private: bool,
}

/// Every registry the host uses, the built-in keys, and notes about skipped registries.
#[derive(Debug, Clone, Default)]
pub struct Registries {
    list: Vec<Registry>,
    builtin: BuiltinKeys,
    notes: Vec<String>,
}

impl Registries {
    /// The registries of `[bots]`: the built-in ones first (when `default_registries` is on
    /// and their key is real), then `[[bots.registry]]`.
    #[must_use]
    pub fn new(config: &BotsConfig, builtin: BuiltinKeys) -> Self {
        let mut list = Vec::new();
        let mut notes = Vec::new();
        if config.default_registries {
            for (name, key) in [
                ("official", &builtin.official),
                ("community", &builtin.community),
            ] {
                match (key, builtin::url(name)) {
                    (Some(key), Some(url)) => list.push(Registry {
                        name: name.to_owned(),
                        url,
                        id: key.id(),
                        key: key.clone(),
                        mirror_dir: None,
                        private: false,
                    }),
                    _ => notes.push(skipped(name)),
                }
            }
        }
        for r in &config.registries {
            if list.iter().any(|known| known.id == r.key.id()) {
                notes.push(format!(
                    "registry \"{}\" skipped: its key is a built-in registry's",
                    r.name
                ));
                continue;
            }
            list.push(Registry {
                name: r.name.clone(),
                url: r.url.clone(),
                id: r.key.id(),
                key: r.key.clone(),
                mirror_dir: r.mirror_dir.clone(),
                private: r.private,
            });
        }
        Self {
            list,
            builtin,
            notes,
        }
    }

    /// The registries in use.
    #[must_use]
    pub fn list(&self) -> &[Registry] {
        &self.list
    }

    /// Why a registry is not in use (a built-in one without a real key).
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// The registry named `name`.
    ///
    /// # Errors
    /// No registry has that name; for a skipped built-in one, the note says why.
    pub fn by_name(&self, name: &str) -> Result<&Registry, String> {
        if let Some(r) = self.list.iter().find(|r| r.name == name) {
            return Ok(r);
        }
        if crate::config::RESERVED_NAMES.contains(&name) {
            return Err(skipped(name));
        }
        Err(format!(
            "no registry named {name:?}; `zaun-host bot registry list` shows them"
        ))
    }

    /// The registry with key id `id`.
    #[must_use]
    pub fn by_id(&self, id: &KeyId) -> Option<&Registry> {
        self.list.iter().find(|r| r.id == *id)
    }

    /// The registry whose catalog URL is exactly `url`.
    #[must_use]
    pub fn by_url(&self, url: &str) -> Option<&Registry> {
        self.list.iter().find(|r| r.url.as_str() == url)
    }

    /// The kind a catalog verified with key `id` gives: Official or Community only when `id`
    /// is the built-in key's, never from a name or a catalog field.
    #[must_use]
    pub fn kind(&self, id: &KeyId) -> SourceKind {
        kind(&self.builtin, id, self.by_id(id).is_some())
    }

    /// The source a package verified through `registry` records.
    #[must_use]
    pub fn source(&self, registry: &Registry) -> BotSource {
        BotSource {
            kind: self.kind(&registry.id),
            registry_id: Some(registry.id.0),
            registry_name: Some(registry.name.clone()),
        }
    }
}

/// The kind for key `id`, given the built-in keys and whether `id` is a configured registry.
#[must_use]
pub fn kind(builtin: &BuiltinKeys, id: &KeyId, configured: bool) -> SourceKind {
    if builtin.official_id() == Some(*id) {
        SourceKind::Official
    } else if builtin.community_id() == Some(*id) {
        SourceKind::Community
    } else if configured {
        SourceKind::ThirdParty
    } else {
        SourceKind::Direct
    }
}

/// The note for a built-in registry without a real key.
fn skipped(name: &str) -> String {
    format!("registry \"{name}\" skipped: no registry key is built into this release")
}
