//! `release.json` (format 1): what a release is, signed by the release key (ADR-0021 §8), and
//! [`judge`]: whether this host may take it.

use serde::Deserialize;

use super::UpdateError;
use super::version::{Channel, Version};

/// The product every manifest of this host names.
pub const PRODUCT: &str = "zaun-host";
/// The manifest format this binary reads.
pub const FORMAT: u32 = 1;
/// Largest `release.json` read.
pub const MAX_MANIFEST: u64 = 64 * 1024;
/// Largest tarball downloaded (0.8.1's are 16–18 MiB).
pub const MAX_TARBALL: u64 = 256 * 1024 * 1024;

/// One release, as its signed manifest describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The release's version.
    pub version: Version,
    /// `stable` or `dev`.
    pub channel: Channel,
    /// The day it was made (`YYYY-MM-DD`), for display.
    pub date: String,
    /// The oldest version that may update to it by itself.
    pub min_from: Option<Version>,
    /// Updating to it needs a step the host cannot take (the release notes say which).
    pub requires_manual: bool,
    /// The release page.
    pub notes_url: Option<String>,
    /// One tarball per architecture.
    pub artifacts: Vec<Artifact>,
}

/// One architecture's tarball.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Artifact {
    /// `x86_64` or `aarch64` (Rust's `std::env::consts::ARCH`).
    pub arch: String,
    /// The file name, beside `release.json`.
    pub file: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256, lower-case hex.
    pub sha256: String,
}

/// As written. Unknown fields are ignored (a newer format bumps `format` when they matter).
#[derive(Debug, Deserialize)]
struct Raw {
    format: u32,
    product: String,
    version: String,
    channel: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    min_from: Option<String>,
    #[serde(default)]
    requires_manual: bool,
    #[serde(default)]
    notes_url: Option<String>,
    artifacts: Vec<Artifact>,
}

impl Manifest {
    /// Parses and checks a manifest's bytes (already verified against the release keys).
    ///
    /// # Errors
    /// [`UpdateError::Manifest`] naming what is wrong.
    pub fn parse(bytes: &[u8]) -> Result<Self, UpdateError> {
        let bad = UpdateError::Manifest;
        let raw: Raw =
            serde_json::from_slice(bytes).map_err(|e| bad(format!("not a manifest: {e}")))?;
        if raw.format != FORMAT {
            return Err(bad(format!(
                "format {} (this host reads {FORMAT}; update it by hand)",
                raw.format
            )));
        }
        if raw.product != PRODUCT {
            return Err(bad(format!("it is for {:?}, not {PRODUCT}", raw.product)));
        }
        let version = Version::parse(&raw.version)
            .ok_or_else(|| bad(format!("version {:?} is not X.Y.Z[-dev.N]", raw.version)))?;
        let channel = Channel::parse(&raw.channel)
            .ok_or_else(|| bad(format!("channel {:?}", raw.channel)))?;
        if (channel == Channel::Dev) != version.is_dev() {
            return Err(bad(format!(
                "version {version} on channel {}",
                channel.name()
            )));
        }
        let min_from = raw
            .min_from
            .filter(|s| !s.is_empty())
            .map(|s| Version::parse(&s).ok_or_else(|| bad(format!("min_from {s:?}"))))
            .transpose()?;
        for a in &raw.artifacts {
            let name_ok = !a.file.is_empty()
                && a.file.len() <= 200
                && !a.file.starts_with('.')
                && a.file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
            if !name_ok {
                return Err(bad(format!("artifact file name {:?}", a.file)));
            }
            if a.sha256.len() != 64
                || !a
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(bad(format!("{}: sha256 is not 64 hex digits", a.file)));
            }
            if a.size == 0 || a.size > MAX_TARBALL {
                return Err(bad(format!("{}: size {}", a.file, a.size)));
            }
        }
        Ok(Self {
            version,
            channel,
            date: raw.date,
            min_from,
            requires_manual: raw.requires_manual,
            notes_url: raw.notes_url,
            artifacts: raw.artifacts,
        })
    }

    /// The tarball for `arch`.
    #[must_use]
    pub fn artifact(&self, arch: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|a| a.arch == arch)
    }
}

/// What a verified manifest means for a host running `current` on `channel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Not newer than what runs (never a downgrade).
    UpToDate,
    /// Newer, and the host may take it.
    Newer,
    /// Newer, but it needs the operator: why.
    Manual(String),
}

/// Whether a host running `current` on `channel` may take `m`.
///
/// # Errors
/// [`UpdateError::Manifest`] when the release is not on the channel or has no tarball for
/// `arch`.
pub fn judge(
    m: &Manifest,
    current: Version,
    channel: Channel,
    arch: &str,
) -> Result<Verdict, UpdateError> {
    if !channel.admits(m.version) || (channel == Channel::Stable && m.channel == Channel::Dev) {
        return Err(UpdateError::Manifest(format!(
            "{} is a {} release; this host follows {}",
            m.version,
            m.channel.name(),
            channel.name()
        )));
    }
    if m.version <= current {
        return Ok(Verdict::UpToDate);
    }
    if m.artifact(arch).is_none() {
        return Err(UpdateError::Manifest(format!(
            "{} has no build for {arch}",
            m.version
        )));
    }
    if m.requires_manual {
        return Ok(Verdict::Manual(format!(
            "{} needs a manual step: read its release notes{}",
            m.version,
            m.notes_url
                .as_deref()
                .map_or(String::new(), |u| format!(" ({u})"))
        )));
    }
    if let Some(min) = m.min_from.filter(|min| current < *min) {
        return Ok(Verdict::Manual(format!(
            "{} updates by itself only from {min} or newer; update to {min} first",
            m.version
        )));
    }
    Ok(Verdict::Newer)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn manifest_json(version: &str, channel: &str, extra: &str) -> String {
        format!(
            r#"{{"format":1,"product":"zaun-host","version":"{version}","channel":"{channel}",
"date":"2026-12-09","min_from":"0.8.0","notes_url":"https://example.org/notes"{extra},
"artifacts":[{{"arch":"x86_64","file":"zaun-host-v{version}-x86_64-linux-musl.tar.gz","size":10,
"sha256":"{h}"}},{{"arch":"aarch64","file":"zaun-host-v{version}-aarch64-linux-musl.tar.gz",
"size":10,"sha256":"{h}"}}],"future_field":true}}"#,
            h = "ab".repeat(32)
        )
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn a_manifest_parses_and_ignores_unknown_fields() {
        let m = Manifest::parse(manifest_json("0.9.0", "stable", "").as_bytes()).unwrap();
        assert_eq!(m.version, v("0.9.0"));
        assert_eq!(m.min_from, Some(v("0.8.0")));
        assert!(!m.requires_manual);
        assert_eq!(m.artifact("aarch64").unwrap().size, 10);
        assert!(m.artifact("riscv64").is_none());
    }

    #[test]
    fn malformed_manifests_are_refused() {
        let good = manifest_json("0.9.0", "stable", "");
        for (from, to) in [
            ("\"format\":1", "\"format\":2"),
            ("\"product\":\"zaun-host\"", "\"product\":\"zaun\""),
            ("\"version\":\"0.9.0\"", "\"version\":\"0.9\""),
            ("\"channel\":\"stable\"", "\"channel\":\"beta\""),
            ("\"channel\":\"stable\"", "\"channel\":\"dev\""),
            ("\"min_from\":\"0.8.0\"", "\"min_from\":\"old\""),
            ("zaun-host-v0.9.0-x86_64", "../zaun-host-v0.9.0-x86_64"),
            ("\"size\":10,", "\"size\":0,"),
            (&"ab".repeat(32), &"AB".repeat(32)),
        ] {
            let bad = good.replacen(from, to, 1);
            assert_ne!(bad, good, "{from}");
            assert!(Manifest::parse(bad.as_bytes()).is_err(), "{to}");
        }
        assert!(Manifest::parse(b"[]").is_err());
        let dev_as_stable = manifest_json("0.9.0-dev.4", "stable", "");
        assert!(Manifest::parse(dev_as_stable.as_bytes()).is_err());
    }

    #[test]
    fn judge_never_downgrades_and_keeps_to_the_channel() {
        let stable = Manifest::parse(manifest_json("0.9.0", "stable", "").as_bytes()).unwrap();
        let dev = Manifest::parse(manifest_json("0.9.1-dev.3", "dev", "").as_bytes()).unwrap();
        let x = "x86_64";
        assert_eq!(
            judge(&stable, v("0.8.1"), Channel::Stable, x).unwrap(),
            Verdict::Newer
        );
        assert_eq!(
            judge(&stable, v("0.9.0"), Channel::Stable, x).unwrap(),
            Verdict::UpToDate
        );
        assert_eq!(
            judge(&stable, v("1.0.0"), Channel::Stable, x).unwrap(),
            Verdict::UpToDate
        );
        assert_eq!(
            judge(&stable, v("0.9.0-dev.7"), Channel::Dev, x).unwrap(),
            Verdict::Newer
        );
        assert!(
            judge(&dev, v("0.8.1"), Channel::Stable, x).is_err(),
            "dev on stable"
        );
        assert_eq!(
            judge(&dev, v("0.9.1-dev.2"), Channel::Dev, x).unwrap(),
            Verdict::Newer
        );
        assert_eq!(
            judge(&dev, v("0.9.1-dev.3"), Channel::Dev, x).unwrap(),
            Verdict::UpToDate
        );
        assert_eq!(
            judge(&dev, v("0.9.1"), Channel::Dev, x).unwrap(),
            Verdict::UpToDate
        );
        assert!(judge(&stable, v("0.8.1"), Channel::Stable, "riscv64").is_err());
    }

    #[test]
    fn judge_leaves_manual_steps_and_old_hosts_to_the_operator() {
        let manual = manifest_json("0.9.0", "stable", ",\"requires_manual\":true");
        let m = Manifest::parse(manual.as_bytes()).unwrap();
        let verdict = judge(&m, v("0.8.1"), Channel::Stable, "x86_64").unwrap();
        assert!(matches!(verdict, Verdict::Manual(why) if why.contains("release notes")));
        let m = Manifest::parse(manifest_json("0.9.0", "stable", "").as_bytes()).unwrap();
        let verdict = judge(&m, v("0.7.9"), Channel::Stable, "x86_64").unwrap();
        assert!(matches!(verdict, Verdict::Manual(why) if why.contains("0.8.0 first")));
    }
}
