//! Field rules of `BotPackage` (§4.9): `app_id`, `version` and `world`, and version
//! precedence for updates (§8.13).

use std::cmp::Ordering;

use super::{APP_ID_MAX, VERSION_MAX, WORLD_MAX};

/// Lowercase reverse-DNS: `[a-z0-9-]+(\.[a-z0-9-]+)+`, 3–64 bytes.
#[must_use]
pub fn valid_app_id(app_id: &str) -> bool {
    let label = |l: &str| {
        !l.is_empty()
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    (3..=APP_ID_MAX).contains(&app_id.len()) && app_id.contains('.') && app_id.split('.').all(label)
}

/// A numeric identifier: digits without a leading zero.
fn numeric(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && (id == "0" || !id.starts_with('0'))
}

/// A pre-release identifier: alphanumerics and hyphens; numeric ones without leading zeros.
fn pre_id(id: &str) -> bool {
    let alnum = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    alnum && (!id.bytes().all(|b| b.is_ascii_digit()) || numeric(id))
}

/// Splits `MAJOR.MINOR.PATCH[-PRE]`; `None` when it is not Semantic Versioning without build
/// metadata.
fn split(version: &str) -> Option<([u64; 3], Option<&str>)> {
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let mut parts = core.split('.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        let part = parts.next().filter(|p| numeric(p))?;
        *slot = part.parse().ok()?;
    }
    if parts.next().is_some() || pre.is_some_and(|p| !p.split('.').all(pre_id)) {
        return None;
    }
    Some((out, pre))
}

/// Semantic Versioning 2.0.0 without build metadata, ≤ 64 bytes.
#[must_use]
pub fn valid_version(version: &str) -> bool {
    version.len() <= VERSION_MAX && split(version).is_some()
}

/// The `zaun:bot` worlds a host built from this crate runs; a package for any other is
/// refused at install and update (it could never load). Kept equal to the bot runtime's list.
pub const SUPPORTED_WORLDS: &[&str] = &[
    "zaun:bot/bot@0.1.0",
    "zaun:bot/bot@0.2.0",
    "zaun:bot/bot@0.3.0",
    "zaun:bot/bot@0.4.0",
    "zaun:bot/bot@0.5.0",
    "zaun:bot/bot@0.6.0",
];

/// The worlds whose bots export `on-review`: only they may ask for the `review` capability
/// (§8.13 "Review").
pub const REVIEW_WORLDS: &[&str] = &[
    "zaun:bot/bot@0.4.0",
    "zaun:bot/bot@0.5.0",
    "zaun:bot/bot@0.6.0",
];

/// `zaun:bot/bot@<semver>`, ≤ 64 bytes.
#[must_use]
pub fn valid_world(world: &str) -> bool {
    world.len() <= WORLD_MAX
        && world
            .strip_prefix("zaun:bot/bot@")
            .is_some_and(|v| split(v).is_some())
}

/// Semantic Versioning precedence of two versions; `None` when either is invalid. An update
/// must be [`Ordering::Greater`] than the installed version (§8.13).
#[must_use]
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let ((ca, pa), (cb, pb)) = (split(a)?, split(b)?);
    Some(ca.cmp(&cb).then_with(|| match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => pre_cmp(x, y),
    }))
}

/// Pre-release precedence: identifier by identifier, numeric below alphanumeric, a shorter
/// list below a longer one with the same prefix.
fn pre_cmp(a: &str, b: &str) -> Ordering {
    let (mut xs, mut ys) = (a.split('.'), b.split('.'));
    loop {
        let (x, y) = match (xs.next(), ys.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => (x, y),
        };
        // Numeric identifiers have no leading zeros, so a longer one is larger; this holds
        // for numbers of any size, not only those that fit a `u64`.
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        let order = match (digits(x), digits(y)) {
            (true, true) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => x.cmp(y),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}
