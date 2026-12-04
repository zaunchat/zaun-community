//! The built-in `official` and `community` registries and their pinned keys.
//!
//! The real keys do not exist yet, so both are placeholders: [`BuiltinKeys::compiled`] has
//! none, and the host skips both registries with a note. A host never ships or accepts a
//! made-up key. With the cargo feature `test-registry-keys` (never in release builds),
//! `ZAUN_HOST_TEST_REGISTRY_KEYS=<official .pub>,<community .pub>` replaces them, for
//! end-to-end tests of the Official and Community marks.

use zaun_registry::spec::{HttpsUrl, KeyId, RegistryKey};

// The test seam must never reach a release build, where an environment variable could replace
// the keys that decide Official and Community.
#[cfg(all(feature = "test-registry-keys", not(debug_assertions)))]
compile_error!(
    "the test-registry-keys feature replaces the built-in registry keys; it is for debug test builds only"
);

/// The official registry's catalog URL.
pub const OFFICIAL_URL: &str = "https://zaunchat.github.io/official-bots/catalog.json";
/// The community registry's catalog URL.
pub const COMMUNITY_URL: &str = "https://zaunchat.github.io/community-bots/catalog.json";

/// The test variable naming the official and community `.pub` files.
pub const TEST_KEYS_VAR: &str = "ZAUN_HOST_TEST_REGISTRY_KEYS";

/// The keys built into this host for the official and community registries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltinKeys {
    /// The official registry key; `None` while it is a placeholder.
    pub official: Option<RegistryKey>,
    /// The community registry key; `None` while it is a placeholder.
    pub community: Option<RegistryKey>,
}

impl BuiltinKeys {
    /// The keys compiled into this build. Today both are placeholders, so both are `None`.
    /// With the `test-registry-keys` feature, the test variable may replace them; the second
    /// value is a warning for the log when it did.
    ///
    /// # Errors
    /// With the feature, a variable whose files cannot be read as registry `.pub` files.
    pub fn compiled() -> Result<(Self, Option<String>), String> {
        #[cfg(feature = "test-registry-keys")]
        if let Ok(paths) = std::env::var(TEST_KEYS_VAR) {
            return test_keys(&paths).map(|k| {
                let warn = format!(
                    "{TEST_KEYS_VAR} replaces the built-in registry keys: a test build, never for real use"
                );
                (k, Some(warn))
            });
        }
        Ok((Self::default(), None))
    }

    /// The official key's id.
    #[must_use]
    pub fn official_id(&self) -> Option<KeyId> {
        self.official.as_ref().map(RegistryKey::id)
    }

    /// The community key's id.
    #[must_use]
    pub fn community_id(&self) -> Option<KeyId> {
        self.community.as_ref().map(RegistryKey::id)
    }
}

/// Reads `<official .pub>,<community .pub>`; an empty side stays a placeholder.
#[cfg(feature = "test-registry-keys")]
pub(super) fn test_keys(paths: &str) -> Result<BuiltinKeys, String> {
    use zaun_registry::keys::{KeyKind, PublicKeyFile};
    let read = |p: &str| -> Result<Option<RegistryKey>, String> {
        if p.trim().is_empty() {
            return Ok(None);
        }
        PublicKeyFile::read(std::path::Path::new(p.trim()))
            .and_then(|f| f.expect_kind(KeyKind::Registry))
            .map(|f| Some(RegistryKey(f.key)))
            .map_err(|d| format!("{TEST_KEYS_VAR}: {}", d.message))
    };
    let (official, community) = paths.split_once(',').unwrap_or((paths, ""));
    Ok(BuiltinKeys {
        official: read(official)?,
        community: read(community)?,
    })
}

/// The URL of a built-in registry.
pub(super) fn url(name: &str) -> Option<HttpsUrl> {
    let text = match name {
        "official" => OFFICIAL_URL,
        "community" => COMMUNITY_URL,
        _ => return None,
    };
    HttpsUrl::try_from(text.to_owned()).ok()
}
