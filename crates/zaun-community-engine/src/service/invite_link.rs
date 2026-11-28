//! Invitation secrets and links (specification §8.6).

use zaun_community_protocol::command::object::AdmissionOverrides;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::encoding::Writer;
use zaun_community_protocol::ids::{CommunityId, InviteSecret};
use zaun_community_protocol::signed::{CommunityDescriptor, HostDelegation, SignedObject};

use super::{Ctx, ServiceError};
use crate::repo::admission::PolicyRecord;
use crate::repo::communities;

/// `SHA3-256("zaun/invite/v1" ‖ 0x00 ‖ secret)` (§8.6).
// SPEC: schema.md's comment names the domain "zaun/invite-secret/v1"; the normative
// specification §8.6 says "zaun/invite/v1", which is used.
#[must_use]
pub fn secret_hash(secret: &InviteSecret) -> [u8; 32] {
    let mut input = b"zaun/invite/v1\0".to_vec();
    input.extend_from_slice(secret.expose());
    content_hash(&input)
}

/// Whether invitation overrides are at least as strict as the policy (§8.6).
pub(super) fn stricter(p: &PolicyRecord, o: &AdmissionOverrides) -> bool {
    o.requires_approval
        .is_none_or(|r| r || !p.requires_approval)
        && o.waiting_period_s.is_none_or(|w| w >= p.waiting_period_s)
        && o.probation_period_s
            .is_none_or(|w| w >= p.probation_period_s)
        && o.newcomer_restrictions
            .is_none_or(|m| m.contains(p.newcomer_restrictions))
}

/// `zaun://join/<base64url(InvitePayload)>` (§8.6).
pub(super) fn link(
    ctx: &Ctx<'_>,
    c: CommunityId,
    secret: &InviteSecret,
    expires_at: Option<u64>,
) -> Result<String, ServiceError> {
    let rec = communities::get(ctx.tx, c)?
        .ok_or_else(|| ServiceError::Internal("community missing".into()))?;
    let bad =
        |e: zaun_community_protocol::encoding::DecodeError| ServiceError::Internal(e.to_string());
    let d = CommunityDescriptor::decode_unverified(&rec.descriptor).map_err(bad)?;
    let g = HostDelegation::decode_unverified(&rec.delegation).map_err(bad)?;
    let mut w = Writer::new();
    w.u8(1);
    w.fixed(c.as_bytes());
    w.fixed(ctx.host.id.as_bytes());
    w.string(g.host_addresses.first().map_or("", String::as_str), 2_048)?;
    w.fixed(secret.expose());
    w.option(expires_at.as_ref(), Writer::put)?;
    w.u16(d.protocol_min);
    w.u16(d.protocol_max);
    Ok(format!(
        "zaun://join/{}",
        zaun_community_protocol::b64::encode(&w.into_bytes())
    ))
}
