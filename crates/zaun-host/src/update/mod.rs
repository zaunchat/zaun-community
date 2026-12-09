//! Self-update (ADR-0021): find a newer release, check it is genuine (the release key compiled
//! in, then size and SHA-256), try it on a copy of `host.db`, back up, swap the binary, `exec`
//! it, and roll back by itself if it does not come up healthy.
//!
//! - [`source`]: GitHub (or a mirror), [`trust`] and [`manifest`]: what makes a release
//!   genuine and whether this host may take it ([`version`]: never a downgrade);
//! - [`stage`]: download, verify, preflight; [`swap`]: back up and replace, or put back;
//! - [`trial`]: the first start after a swap; [`runner`]: the checks while `run` serves;
//! - [`install`]: whether this install may replace its binary (never in a container).
//!
//! `[update] mode = "notify"` is the default: it logs a newer release and changes nothing.

pub mod config;
pub mod install;
pub mod manifest;
pub mod runner;
pub mod source;
pub mod stage;
pub mod state;
pub mod swap;
pub mod tarball;
pub mod trial;
pub mod trust;
pub mod version;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zaun_community_engine::clock::Clock;

pub use config::{Mode, UpdateConfig, Window};
pub use version::{Channel, Version};

use crate::layout::Layout;
use manifest::Verdict;
use source::{Fetch, Origin, Release};
use trust::ReleaseKey;

/// Why an update step failed. Messages name files, URLs and versions; nothing secret.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// A request failed.
    #[error("fetch: {0}")]
    Fetch(String),
    /// Nothing at that URL.
    #[error("{0}: not found")]
    NotFound(String),
    /// The signature is missing or does not verify against the release keys.
    #[error("signature: {0}")]
    Signature(&'static str),
    /// The manifest is malformed, or not a release this host may take.
    #[error("release.json: {0}")]
    Manifest(String),
    /// The tarball is not the one the manifest names.
    #[error("{0}")]
    Digest(String),
    /// The tarball holds no usable binary.
    #[error("tarball: {0}")]
    Tarball(String),
    /// The new binary failed its preflight; nothing was replaced.
    #[error("preflight: {0}")]
    Preflight(String),
    /// The pre-update backup, or putting it back, failed.
    #[error("backup: {0}")]
    Backup(String),
    /// `update rollback` with no `update/previous/`.
    #[error("there is no previous version to roll back to (update/previous/ is empty)")]
    NothingToRollBack,
    /// This install may not replace its binary.
    #[error("{0}")]
    NotReplaceable(String),
    /// A file in `update/` or the binary could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
}

impl UpdateError {
    /// An I/O error on `path`.
    #[must_use]
    pub fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}

/// The architecture name releases use for this build.
pub const ARCH: &str = std::env::consts::ARCH;

/// What a check found.
#[derive(Debug, Clone)]
pub struct Checked {
    /// The newest release on the channel, verified; `None` when there is none with a
    /// manifest.
    pub release: Option<Release>,
    /// What it means for this host.
    pub verdict: Verdict,
}

impl Checked {
    /// The newer release this host may take.
    #[must_use]
    pub fn newer(&self) -> Option<&Release> {
        matches!(self.verdict, Verdict::Newer)
            .then_some(self.release.as_ref())
            .flatten()
    }
}

/// Checks and stages releases for one data directory.
#[derive(Clone)]
pub struct Updater {
    /// `[update]`.
    pub config: UpdateConfig,
    /// The data directory.
    pub layout: Layout,
    /// How requests are made.
    pub fetch: Arc<dyn Fetch>,
    /// The release keys trusted.
    pub keys: &'static [ReleaseKey],
    /// This binary's version.
    pub current: Version,
    /// The clock.
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updater")
            .field("config", &self.config)
            .field("layout", &self.layout)
            .field("current", &self.current)
            .finish_non_exhaustive()
    }
}

impl Updater {
    /// For the configured host: GitHub or `[update] url`, through `[update] http_proxy`, the
    /// compiled-in keys and this binary's version.
    ///
    /// # Errors
    /// [`UpdateError::Fetch`] for an unusable proxy.
    pub fn new(
        config: UpdateConfig,
        layout: Layout,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, UpdateError> {
        let fetch = source::Http::new(
            config.http_proxy.as_deref(),
            std::time::Duration::from_secs(600),
        )?;
        Ok(Self {
            config,
            layout,
            fetch: Arc::new(fetch),
            keys: trust::RELEASE_KEYS,
            current: Version::current(),
            clock,
        })
    }

    fn origin(&self) -> Origin {
        self.config
            .url
            .clone()
            .map_or(Origin::GitHub, Origin::Mirror)
    }

    /// The newest release on `channel` and what it means here; recorded in `state.json`.
    ///
    /// # Errors
    /// [`UpdateError`] when it cannot be fetched or does not verify (also recorded).
    pub fn check(&self, channel: Channel) -> Result<Checked, UpdateError> {
        let paths = state::Paths::new(&self.layout);
        let found =
            source::latest(&*self.fetch, &self.origin(), channel, self.keys).and_then(|release| {
                let verdict = match &release {
                    Some(r) => manifest::judge(&r.manifest, self.current, channel, ARCH)?,
                    None => Verdict::UpToDate,
                };
                Ok(Checked { release, verdict })
            });
        let now = self.clock.now_ms();
        let _ = state::update_state(&paths, |s| {
            s.checked_ms = Some(now);
            match &found {
                Ok(c) => {
                    s.latest = c.release.as_ref().map(|r| r.manifest.version.to_string());
                    s.check_error = None;
                }
                Err(e) => s.check_error = Some(e.to_string()),
            }
        });
        found
    }

    /// Downloads and verifies `release` into `update/staged/`, then tries it
    /// ([`stage::preflight`]). `in_use`: a host serves on this data directory.
    ///
    /// # Errors
    /// [`UpdateError`]; nothing is staged then.
    pub fn stage(
        &self,
        release: &Release,
        config_path: &Path,
        in_use: bool,
    ) -> Result<stage::Staged, UpdateError> {
        let staged = stage::download(release, &*self.fetch, &self.layout, ARCH)?;
        if let Err(e) = stage::preflight(&staged, &self.layout, config_path, in_use) {
            let _ = state::remove_dir(&state::Paths::new(&self.layout).staged());
            return Err(e);
        }
        Ok(staged)
    }

    /// Whether automatic updates skip `version` (it was rolled back here).
    #[must_use]
    pub fn skipped(&self, version: Version) -> bool {
        let s = version.to_string();
        state::load_state(&state::Paths::new(&self.layout))
            .skipped
            .contains(&s)
    }
}

/// Replaces this process with `exe`, same arguments and environment (ADR-0021 §4.6). Open
/// files are close-on-exec, so the store lock goes with the old image. Returns only on
/// failure.
#[must_use]
pub fn exec(exe: &Path) -> UpdateError {
    use std::os::unix::process::CommandExt;
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let e = std::process::Command::new(exe).args(args).exec();
    UpdateError::io(exe, e)
}

/// Unix milliseconds as `YYYY-MM-DD HH:MM UTC`.
#[must_use]
pub fn utc(ms: u64) -> String {
    let secs = ms / 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        (rem % 3600) / 60
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn utc_dates() {
        assert_eq!(super::utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(
            super::utc(1_765_324_800_000 + 3_660_000),
            "2025-12-10 01:01 UTC"
        );
        assert_eq!(super::utc(951_782_400_000), "2000-02-29 00:00 UTC");
    }
}
