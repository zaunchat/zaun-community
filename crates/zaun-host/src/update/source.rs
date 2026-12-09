//! Where releases come from (ADR-0021 §2): GitHub, or one mirror URL. Plain `GET`s that
//! say only `User-Agent: zaun-host`: no version, no host id, no cookies.

use std::time::Duration;

use serde::Deserialize;

use super::UpdateError;
use super::manifest::{MAX_MANIFEST, Manifest};
use super::trust::{self, MAX_SIGNATURE, ReleaseKey};
use super::version::{Channel, Version};

/// The repository releases are published from.
pub const REPO: &str = "https://github.com/zaunchat/zaun-community";
/// Its releases, newest first, through the API (dev channel).
const API_RELEASES: &str =
    "https://api.github.com/repos/zaunchat/zaun-community/releases?per_page=30";
/// The manifest's file name, and its signature's.
pub const MANIFEST: &str = "release.json";
/// The signature beside it.
pub const SIGNATURE: &str = "release.json.sig";
/// Largest API answer read.
const MAX_API: u64 = 4 * 1024 * 1024;

/// One `GET`.
pub trait Fetch: Send + Sync + std::fmt::Debug {
    /// The body of `url` (redirects followed), at most `max` bytes; `Ok(None)` on HTTP 404.
    ///
    /// # Errors
    /// [`UpdateError::Fetch`] on any other failure or status, or a body over `max`.
    fn get(&self, url: &str, max: u64) -> Result<Option<Vec<u8>>, UpdateError>;
}

/// [`Fetch`] over https with ureq (rustls), through `[update] http_proxy` or else
/// `HTTPS_PROXY`/`ALL_PROXY`.
#[derive(Debug)]
pub struct Http {
    agent: ureq::Agent,
    loopback_http: bool,
}

impl Http {
    /// An https-only client; `proxy` (`socks5h://` or `http://`) when given.
    ///
    /// # Errors
    /// [`UpdateError::Fetch`] for a proxy URL ureq refuses.
    pub fn new(proxy: Option<&str>, timeout: Duration) -> Result<Self, UpdateError> {
        Self::build(proxy, timeout, false)
    }

    /// Also plain `http://` to `127.0.0.1` or `localhost`: a test's release server only.
    ///
    /// # Errors
    /// As [`Http::new`].
    #[doc(hidden)]
    pub fn with_loopback_http(timeout: Duration) -> Result<Self, UpdateError> {
        Self::build(None, timeout, true)
    }

    fn build(proxy: Option<&str>, timeout: Duration, loopback: bool) -> Result<Self, UpdateError> {
        let proxy = match proxy {
            Some(p) => Some(
                ureq::Proxy::new(p)
                    .map_err(|_| UpdateError::Fetch("update.http_proxy is not usable".into()))?,
            ),
            None if loopback => None,
            None => ureq::Proxy::try_from_env(),
        };
        let config = ureq::Agent::config_builder()
            .https_only(!loopback)
            .max_redirects(5)
            .http_status_as_error(false)
            .user_agent("zaun-host")
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(timeout))
            .proxy(proxy)
            .build();
        Ok(Self {
            agent: ureq::Agent::new_with_config(config),
            loopback_http: loopback,
        })
    }
}

impl Fetch for Http {
    fn get(&self, url: &str, max: u64) -> Result<Option<Vec<u8>>, UpdateError> {
        let https = url.starts_with("https://");
        let loopback = url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:");
        if !https && !(self.loopback_http && loopback) {
            return Err(UpdateError::Fetch(format!("{url}: not https")));
        }
        let fail = |e: ureq::Error| UpdateError::Fetch(format!("{url}: {e}"));
        let mut response = self
            .agent
            .get(url)
            .header("Accept", "application/octet-stream, application/json")
            .call()
            .map_err(fail)?;
        match response.status().as_u16() {
            200 => {}
            404 => return Ok(None),
            s => return Err(UpdateError::Fetch(format!("{url}: HTTP {s}"))),
        }
        response
            .body_mut()
            .with_config()
            .limit(max)
            .read_to_vec()
            .map(Some)
            .map_err(fail)
    }
}

/// Where to look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// This repository's GitHub releases.
    GitHub,
    /// One `release.json` URL; its signature and tarballs are beside it.
    Mirror(String),
}

/// A release whose manifest verified.
#[derive(Debug, Clone)]
pub struct Release {
    /// The manifest.
    pub manifest: Manifest,
    /// Its exact bytes, and its signature's.
    pub manifest_bytes: Vec<u8>,
    /// `release.json.sig` as fetched.
    pub signature: Vec<u8>,
    /// The id of the key that signed it.
    pub key_id: &'static str,
    /// The folder its files are in (ends with `/`).
    pub base: String,
}

impl Release {
    /// The URL of `file`, beside the manifest.
    #[must_use]
    pub fn url(&self, file: &str) -> String {
        format!("{}{file}", self.base)
    }
}

/// The newest release on `channel` from `origin`, verified against `keys`; `None` when there
/// is none with a manifest (releases before 0.8.2 have none).
///
/// # Errors
/// [`UpdateError`] when it cannot be fetched or does not verify.
pub fn latest(
    fetch: &dyn Fetch,
    origin: &Origin,
    channel: Channel,
    keys: &'static [ReleaseKey],
) -> Result<Option<Release>, UpdateError> {
    let stable = || format!("{REPO}/releases/latest/download/");
    let base = match (origin, channel) {
        (Origin::Mirror(url), _) => {
            let dir = url.rsplit_once('/').map_or(url.as_str(), |(d, _)| d);
            return match fetch_release(fetch, url, &format!("{dir}/"), keys) {
                Ok(r) => Ok(Some(r)),
                Err(UpdateError::NotFound(_)) => Ok(None),
                Err(e) => Err(e),
            };
        }
        (Origin::GitHub, Channel::Stable) => stable(),
        // Falls back to the newest stable release when the API does not answer.
        (Origin::GitHub, Channel::Dev) => match newest_tag(fetch) {
            Ok(Some(tag)) => format!("{REPO}/releases/download/{tag}/"),
            Ok(None) | Err(_) => stable(),
        },
    };
    let url = format!("{base}{MANIFEST}");
    match fetch_release(fetch, &url, &base, keys) {
        Ok(mut r) => {
            // The tarballs of exactly this version, not whatever `latest` is by then.
            r.base = format!("{REPO}/releases/download/v{}/", r.manifest.version);
            Ok(Some(r))
        }
        Err(UpdateError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

fn fetch_release(
    fetch: &dyn Fetch,
    url: &str,
    base: &str,
    keys: &'static [ReleaseKey],
) -> Result<Release, UpdateError> {
    let manifest_bytes = fetch
        .get(url, MAX_MANIFEST)?
        .ok_or_else(|| UpdateError::NotFound(url.to_owned()))?;
    let sig_url = format!("{url}.sig");
    let signature = fetch
        .get(&sig_url, MAX_SIGNATURE)?
        .ok_or(UpdateError::Signature(
            "the release has no release.json.sig",
        ))?;
    let key = trust::verify(&manifest_bytes, &signature, keys)?;
    let manifest = Manifest::parse(&manifest_bytes)?;
    Ok(Release {
        manifest,
        manifest_bytes,
        signature,
        key_id: key.id,
        base: base.to_owned(),
    })
}

/// The newest release tag (by version) that has a manifest, from the API.
fn newest_tag(fetch: &dyn Fetch) -> Result<Option<String>, UpdateError> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
    }
    #[derive(Deserialize)]
    struct Rel {
        tag_name: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    let body = fetch
        .get(API_RELEASES, MAX_API)?
        .ok_or_else(|| UpdateError::Fetch("the releases API answered 404".into()))?;
    let releases: Vec<Rel> = serde_json::from_slice(&body)
        .map_err(|e| UpdateError::Fetch(format!("the releases API: {e}")))?;
    Ok(releases
        .into_iter()
        .filter(|r| !r.draft && r.assets.iter().any(|a| a.name == MANIFEST))
        .filter_map(|r| Version::parse(&r.tag_name).map(|v| (v, r.tag_name)))
        .max_by_key(|(v, _)| *v)
        .map(|(_, tag)| tag))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::update::manifest::tests::manifest_json;
    use crate::update::trust::tests::{sign, test_key};

    /// Answers from a map; anything else is a 404. Records what was asked.
    #[derive(Debug, Default)]
    pub(crate) struct MapFetch {
        pub(crate) files: HashMap<String, Vec<u8>>,
        pub(crate) asked: Mutex<Vec<String>>,
        pub(crate) fail: Vec<String>,
    }

    impl Fetch for MapFetch {
        fn get(&self, url: &str, max: u64) -> Result<Option<Vec<u8>>, UpdateError> {
            self.asked.lock().unwrap().push(url.to_owned());
            if self.fail.iter().any(|f| f == url) {
                return Err(UpdateError::Fetch(format!("{url}: refused")));
            }
            match self.files.get(url) {
                Some(b) if b.len() as u64 > max => Err(UpdateError::Fetch("too big".into())),
                Some(b) => Ok(Some(b.clone())),
                None => Ok(None),
            }
        }
    }

    fn keys() -> &'static [ReleaseKey] {
        let (_, k) = test_key(9);
        Box::leak(Box::new([k]))
    }

    fn publish(f: &mut MapFetch, base: &str, version: &str, channel: &str) {
        let (s, _) = test_key(9);
        let m = manifest_json(version, channel, "");
        f.files
            .insert(format!("{base}release.json.sig"), sign(&s, m.as_bytes()));
        f.files
            .insert(format!("{base}release.json"), m.into_bytes());
    }

    #[test]
    fn stable_reads_the_latest_release_and_pins_its_version() {
        let mut f = MapFetch::default();
        publish(
            &mut f,
            &format!("{REPO}/releases/latest/download/"),
            "0.9.0",
            "stable",
        );
        let r = latest(&f, &Origin::GitHub, Channel::Stable, keys())
            .unwrap()
            .unwrap();
        assert_eq!(r.manifest.version.to_string(), "0.9.0");
        assert_eq!(
            r.url("x.tar.gz"),
            format!("{REPO}/releases/download/v0.9.0/x.tar.gz")
        );
        assert!(
            !f.asked
                .lock()
                .unwrap()
                .iter()
                .any(|u| u.contains("api.github.com"))
        );
    }

    #[test]
    fn dev_takes_the_newest_tag_with_a_manifest_and_falls_back_to_stable() {
        let mut f = MapFetch::default();
        let api = r#"[{"tag_name":"v0.9.1-dev.30","draft":false,"assets":[{"name":"x"}]},
            {"tag_name":"v0.9.1-dev.4","draft":false,"assets":[{"name":"release.json"}]},
            {"tag_name":"v0.9.1-dev.12","draft":false,"assets":[{"name":"release.json"}]},
            {"tag_name":"v0.9.2-dev.1","draft":true,"assets":[{"name":"release.json"}]},
            {"tag_name":"v0.9.0","draft":false,"assets":[{"name":"release.json"}]}]"#;
        f.files
            .insert(API_RELEASES.to_owned(), api.as_bytes().to_vec());
        publish(
            &mut f,
            &format!("{REPO}/releases/download/v0.9.1-dev.12/"),
            "0.9.1-dev.12",
            "dev",
        );
        publish(
            &mut f,
            &format!("{REPO}/releases/latest/download/"),
            "0.9.0",
            "stable",
        );
        let r = latest(&f, &Origin::GitHub, Channel::Dev, keys())
            .unwrap()
            .unwrap();
        assert_eq!(r.manifest.version.to_string(), "0.9.1-dev.12");
        f.fail.push(API_RELEASES.to_owned());
        let r = latest(&f, &Origin::GitHub, Channel::Dev, keys())
            .unwrap()
            .unwrap();
        assert_eq!(
            r.manifest.version.to_string(),
            "0.9.0",
            "the API failed: stable"
        );
    }

    #[test]
    fn no_manifest_is_no_update_and_a_bad_signature_is_an_error() {
        let f = MapFetch::default();
        assert!(
            latest(&f, &Origin::GitHub, Channel::Stable, keys())
                .unwrap()
                .is_none()
        );
        let mut f = MapFetch::default();
        let base = format!("{REPO}/releases/latest/download/");
        publish(&mut f, &base, "0.9.0", "stable");
        f.files.insert(
            format!("{base}release.json"),
            manifest_json("0.9.9", "stable", "").into_bytes(),
        );
        assert!(matches!(
            latest(&f, &Origin::GitHub, Channel::Stable, keys()),
            Err(UpdateError::Signature(_))
        ));
    }

    #[test]
    fn a_mirror_serves_the_manifest_and_files_beside_it() {
        let mut f = MapFetch::default();
        publish(&mut f, "https://mirror.example/zh/", "0.9.0", "stable");
        let origin = Origin::Mirror("https://mirror.example/zh/release.json".into());
        let r = latest(&f, &origin, Channel::Stable, keys())
            .unwrap()
            .unwrap();
        assert_eq!(r.url("a.tar.gz"), "https://mirror.example/zh/a.tar.gz");
    }

    #[test]
    fn http_refuses_plain_http_except_to_a_test_server() {
        let h = Http::new(None, Duration::from_secs(1)).unwrap();
        assert!(h.get("http://example.org/release.json", 10).is_err());
        let t = Http::with_loopback_http(Duration::from_secs(1)).unwrap();
        assert!(t.get("http://example.org/release.json", 10).is_err());
    }
}
