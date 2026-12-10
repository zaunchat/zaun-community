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
/// The 0.x worlds are frozen: no new 0.x world is made (ADR-0021). From 1.0 the list names
/// the newest 1.x world only; see [`runs_on`].
pub const SUPPORTED_WORLDS: &[&str] = &[
    "zaun:bot/bot@0.1.0",
    "zaun:bot/bot@0.2.0",
    "zaun:bot/bot@0.3.0",
    "zaun:bot/bot@0.4.0",
    "zaun:bot/bot@0.5.0",
    "zaun:bot/bot@0.6.0",
    "zaun:bot/bot@1.1.0",
];

/// The worlds whose bots export `on-review`: only they may ask for the `review` capability
/// (§8.13 "Review").
pub const REVIEW_WORLDS: &[&str] = &[
    "zaun:bot/bot@0.4.0",
    "zaun:bot/bot@0.5.0",
    "zaun:bot/bot@0.6.0",
];

/// `(major, minor)` of a `zaun:bot/bot@<semver>` world; `None` for anything else.
#[must_use]
pub fn world_line(world: &str) -> Option<(u64, u64)> {
    let ([major, minor, _], _) = split(world.strip_prefix("zaun:bot/bot@")?)?;
    Some((major, minor))
}

/// Whether a host whose worlds are `host` runs a package whose header names `world`
/// (ADR-0021). The 0.x worlds are frozen and named one by one. From 1.0 a world grows
/// additively within its major version: a 1.x header names the oldest 1.x world that has
/// everything the component imports, and a host that lists `zaun:bot/bot@1.N.0` runs every
/// `1.m` with `m ≤ N` (wasmtime links a `1.m` import to the host's `1.N` definition; the
/// runtime's link check confirms it at load).
#[must_use]
pub fn runs_on(host: &[&str], world: &str) -> bool {
    if host.contains(&world) {
        return true;
    }
    match world_line(world) {
        Some((major, minor)) if major >= 1 => host
            .iter()
            .filter_map(|w| world_line(w))
            .any(|(m, n)| m == major && n >= minor),
        _ => false,
    }
}

/// [`runs_on`] this host's [`SUPPORTED_WORLDS`].
#[must_use]
pub fn host_runs(world: &str) -> bool {
    runs_on(SUPPORTED_WORLDS, world)
}

/// Whether a bot built for `world` exports `on-review` (§8.13 "Review"): the
/// [`REVIEW_WORLDS`], and every world from 1.0 on.
#[must_use]
pub fn reviews(world: &str) -> bool {
    REVIEW_WORLDS.contains(&world) || world_line(world).is_some_and(|(major, _)| major >= 1)
}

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

#[cfg(test)]
mod world_tests {
    use super::*;

    #[test]
    fn zero_x_worlds_are_named_one_by_one_and_one_x_by_line() {
        let host = [
            "zaun:bot/bot@0.5.0",
            "zaun:bot/bot@0.6.0",
            "zaun:bot/bot@1.4.0",
        ];
        assert!(runs_on(&host, "zaun:bot/bot@0.6.0"));
        assert!(!runs_on(&host, "zaun:bot/bot@0.7.0"));
        assert!(!runs_on(&host, "zaun:bot/bot@0.4.0"));
        // A 1.x header names the oldest 1.x world with everything the bot uses.
        assert!(runs_on(&host, "zaun:bot/bot@1.0.0"));
        assert!(runs_on(&host, "zaun:bot/bot@1.4.0"));
        assert!(!runs_on(&host, "zaun:bot/bot@1.5.0"));
        assert!(!runs_on(&host, "zaun:bot/bot@2.0.0"));
        assert!(!runs_on(&host, "zaun:bot/other@1.0.0"));
        assert_eq!(world_line("zaun:bot/bot@1.4.0"), Some((1, 4)));
        assert_eq!(world_line("zaun:bot/bot@x"), None);
        assert!(reviews("zaun:bot/bot@1.0.0") && reviews("zaun:bot/bot@0.4.0"));
        assert!(!reviews("zaun:bot/bot@0.3.0"));
    }
}
