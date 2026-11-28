//! Version rules (§1.1).

use super::{ErrorBody, VersionRange};

/// Chooses the highest version in both ranges (`session.hello`, §6.2).
///
/// # Errors
/// `UNSUPPORTED_VERSION` carrying `host` when the ranges do not overlap (or `client` is empty,
/// `min > max`). Send it as a version-1 envelope (`ResponseEnvelope::error` does); the
/// connection stays unnegotiated.
pub fn negotiate(client: VersionRange, host: VersionRange) -> Result<u16, ErrorBody> {
    let high = client.max.min(host.max);
    let low = client.min.max(host.min);
    if low <= high {
        Ok(high)
    } else {
        Err(ErrorBody::unsupported_version(host))
    }
}

/// Checks an inbound envelope's `v` against the connection's negotiated version.
///
/// After negotiation `v` MUST equal it; otherwise `UNSUPPORTED_VERSION` with this crate's
/// range ([`VersionRange::CURRENT`]). Before negotiation any `v` passes: only `session.hello`
/// is answered then (anything else gets `HELLO_REQUIRED`), and its `versions` body decides.
///
/// # Errors
/// `UNSUPPORTED_VERSION` when `v` differs from the negotiated version.
// SPEC: §1.1 does not say which `v` an un-negotiated `session.hello` carries. The frozen fields
// exist "so that session.hello ... can always be exchanged", so we accept any `v` there rather
// than reject a newer client's hello that would negotiate down to 1.
pub fn check_version(v: u16, negotiated: Option<u16>) -> Result<(), ErrorBody> {
    match negotiated {
        Some(n) if n != v => Err(ErrorBody::unsupported_version(VersionRange::CURRENT)),
        _ => Ok(()),
    }
}
