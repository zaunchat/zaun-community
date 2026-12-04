//! State-free rules of manifests and grants (§4.9, §8.13).

use super::{Capabilities, Grants, Manifest};
use crate::command::object::embed::link;
use crate::command::{BodyError, Validate, check};
use crate::limits::{BOT_DESCRIPTION_MAX, BOT_NETWORK_HOSTS, BOT_STORAGE_MAX, DISPLAY_NAME};
use crate::signed::{valid_app_id, valid_version};

/// A DNS name, optionally with one leading `*.` label: letters, digits and `-`, at least two
/// labels, ≤ 253 bytes, lower case.
#[must_use]
pub fn host_pattern_ok(host: &str) -> bool {
    let name = host.strip_prefix("*.").unwrap_or(host);
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    // The last label is never all digits, so IP literals are not host names.
    let tld = name.rsplit('.').next().unwrap_or_default();
    name.len() <= 253
        && name.split('.').count() >= 2
        && name.split('.').all(label)
        && !tld.bytes().all(|b| b.is_ascii_digit())
}

impl Capabilities {
    /// ≤ 32 valid, distinct hosts and storage ≤ 1 GiB.
    pub(crate) fn check(&self, field: &str) -> Result<(), BodyError> {
        check::count(
            &format!("{field}.network"),
            self.network.len(),
            BOT_NETWORK_HOSTS,
        )?;
        check::unique(&format!("{field}.network"), &self.network)?;
        if !self.network.iter().all(|h| host_pattern_ok(h)) {
            return Err(BodyError::bad(
                &format!("{field}.network"),
                "is not a host name",
            ));
        }
        check::range(
            &format!("{field}.storage_bytes"),
            self.storage_bytes,
            0,
            BOT_STORAGE_MAX,
        )
    }
}

impl Validate for Grants {
    fn validate(&self) -> Result<(), BodyError> {
        check::known_bits("grants.permissions", self.permissions)?;
        self.capabilities.check("grants.capabilities")
    }
}

impl Validate for Manifest {
    fn validate(&self) -> Result<(), BodyError> {
        if !valid_app_id(&self.app_id) {
            return Err(BodyError::bad(
                "manifest.app_id",
                "is not a lowercase reverse-DNS name",
            ));
        }
        if !valid_version(&self.version) {
            return Err(BodyError::bad(
                "manifest.version",
                "is not a semantic version",
            ));
        }
        check::text("manifest.name", &self.name, DISPLAY_NAME)?;
        check::opt_text(
            "manifest.description",
            self.description.as_deref(),
            (0, BOT_DESCRIPTION_MAX),
        )?;
        check::known_bits("manifest.permissions", self.permissions)?;
        self.capabilities.check("manifest.capabilities")?;
        check::count("manifest.events", self.events.len(), 64)?;
        if let Some(e) = self.events.iter().find(|e| !super::events::known(e)) {
            return Err(BodyError::bad(
                "manifest.events",
                format!("{e} is not an event type or group"),
            ));
        }
        if let Some(url) = &self.update_url {
            link("manifest.update_url", url)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(host_pattern_ok("api.example.com"));
        assert!(host_pattern_ok("*.example.com"));
        assert!(!host_pattern_ok("*"));
        assert!(!host_pattern_ok("localhost"));
        assert!(!host_pattern_ok("a.*.com"));
        assert!(!host_pattern_ok("127.0.0.1"));
    }
}
