//! State-free rules of manifests and grants (§4.9, §8.13).

use super::{Capabilities, ConfigKey, Grants, Manifest};
use crate::command::object::embed::link;
use crate::command::{BodyError, Validate, check};
use crate::limits::{
    BOT_CONFIG_KEYS, BOT_CONFIG_VALUE_MAX, BOT_DESCRIPTION_MAX, BOT_LOCAL_NETWORK,
    BOT_NETWORK_HOSTS, BOT_STORAGE_MAX, DISPLAY_NAME,
};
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

/// A `local_network` entry: `host:port` exactly, where host is `localhost`, an IPv4
/// literal, a bracketed IPv6 literal or a lowercase DNS name, and port 1-65535 without a
/// leading zero. No scheme, path or wildcard.
#[must_use]
pub fn local_address_ok(addr: &str) -> bool {
    let Some((host, port)) = addr.rsplit_once(':') else {
        return false;
    };
    let port_ok = port.parse::<u16>().is_ok_and(|p| p != 0) && !port.starts_with('0');
    let ipv6 = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok());
    let name = !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    port_ok && (ipv6 || name)
}

/// A `config` key: `[a-z][a-z0-9_]{0,63}`.
#[must_use]
pub fn config_key_ok(key: &str) -> bool {
    let mut bytes = key.bytes();
    key.len() <= 64
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// ≤ 32 keys, each named by [`config_key_ok`] with a 1-200 scalar description and a default
/// of ≤ 4 KiB, none on a secret.
fn check_config(config: &std::collections::BTreeMap<String, ConfigKey>) -> Result<(), BodyError> {
    check::count("manifest.config", config.len(), BOT_CONFIG_KEYS)?;
    for (key, k) in config {
        let field = format!("manifest.config.{key}");
        if !config_key_ok(key) {
            return Err(BodyError::bad(&field, "is not a lowercase key"));
        }
        check::text(&format!("{field}.description"), &k.description, (1, 200))?;
        match &k.default {
            Some(_) if k.secret => {
                return Err(BodyError::bad(&field, "a secret has no default"));
            }
            Some(d) if d.len() > BOT_CONFIG_VALUE_MAX => {
                return Err(BodyError::bad(&format!("{field}.default"), "is over 4 KiB"));
            }
            _ => {}
        }
    }
    Ok(())
}

impl Capabilities {
    /// ≤ 32 valid, distinct hosts, ≤ 8 valid, distinct local addresses and storage ≤ 1 GiB.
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
        let local = format!("{field}.local_network");
        check::count(&local, self.local_network.len(), BOT_LOCAL_NETWORK)?;
        check::unique(&local, &self.local_network)?;
        if !self.local_network.iter().all(|a| local_address_ok(a)) {
            return Err(BodyError::bad(&local, "is not host:port"));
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
        check_config(&self.config)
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
