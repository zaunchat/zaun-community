//! [`Version`]: the release versions zaun-host uses (`X.Y.Z` and `X.Y.Z-dev.N`), ordered as
//! semver orders them, and [`Channel`].

use std::cmp::Ordering;
use std::fmt;

use serde::Deserialize;

/// A release version: `X.Y.Z` (stable) or `X.Y.Z-dev.N` (a dev prerelease). Nothing else is
/// a zaun-host release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version {
    /// Major.
    pub major: u64,
    /// Minor.
    pub minor: u64,
    /// Patch.
    pub patch: u64,
    /// `N` of `-dev.N`, or `None` for a stable version.
    pub dev: Option<u64>,
}

impl Version {
    /// Parses `X.Y.Z` or `X.Y.Z-dev.N` (a leading `v` allowed, as in tags). Numbers have no
    /// leading zeros.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let (core, dev) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(number(pre.strip_prefix("dev.")?)?)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let (major, minor, patch) = (
            number(parts.next()?)?,
            number(parts.next()?)?,
            number(parts.next()?)?,
        );
        parts.next().is_none().then_some(Self {
            major,
            minor,
            patch,
            dev,
        })
    }

    /// The version of this binary.
    ///
    /// # Panics
    /// Never in a release: CI writes a valid version (`release.yml`), and a test checks this
    /// crate's.
    #[must_use]
    pub fn current() -> Self {
        #[allow(clippy::expect_used)]
        Self::parse(env!("CARGO_PKG_VERSION")).expect("the crate version is X.Y.Z[-dev.N]")
    }

    /// Whether this is a dev prerelease.
    #[must_use]
    pub const fn is_dev(&self) -> bool {
        self.dev.is_some()
    }
}

fn number(s: &str) -> Option<u64> {
    let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let no_leading_zero = s == "0" || !s.starts_with('0');
    if digits && no_leading_zero {
        s.parse().ok()
    } else {
        None
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.dev, other.dev) {
                // A prerelease comes before its release.
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(&b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(n) = self.dev {
            write!(f, "-dev.{n}")?;
        }
        Ok(())
    }
}

/// Which releases a host follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Stable releases only (the default).
    #[default]
    Stable,
    /// Every release, dev prereleases included.
    Dev,
}

impl Channel {
    /// The channel's name, as the config and manifests spell it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Dev => "dev",
        }
    }

    /// Parses `stable` or `dev`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "stable" => Some(Self::Stable),
            "dev" => Some(Self::Dev),
            _ => None,
        }
    }

    /// Whether a release of `version` belongs on this channel.
    #[must_use]
    pub const fn admits(self, version: Version) -> bool {
        match self {
            Self::Stable => !version.is_dev(),
            Self::Dev => true,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn versions_parse_strictly() {
        assert_eq!(
            v("v0.8.2-dev.23"),
            Version {
                major: 0,
                minor: 8,
                patch: 2,
                dev: Some(23)
            }
        );
        assert_eq!(v("1.2.3").to_string(), "1.2.3");
        assert_eq!(v("0.8.2-dev.0").to_string(), "0.8.2-dev.0");
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.3-rc.1",
            "1.2.3-dev",
            "1.2.3-dev.01",
            "1.2.3-",
            "a.b.c",
            "1.2.3 ",
            "-1.2.3",
            "1.2.3+build",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn versions_order_as_semver() {
        let order = [
            "0.8.1",
            "0.8.2-dev.3",
            "0.8.2-dev.23",
            "0.8.2",
            "0.8.10",
            "0.9.0-dev.1",
            "0.9.0",
            "1.0.0",
        ];
        for pair in order.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn stable_admits_no_prerelease() {
        assert!(Channel::Stable.admits(v("0.9.0")));
        assert!(!Channel::Stable.admits(v("0.9.0-dev.1")));
        assert!(Channel::Dev.admits(v("0.9.0-dev.1")));
        assert!(Channel::Dev.admits(v("0.9.0")));
    }

    #[test]
    fn this_crate_has_a_release_version() {
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
    }
}
