//! Invitation secrets and links (specification §8.6).

use hkdf::SimpleHkdf;
use rusqlite::Connection;
use serde_json::{Map, Value};
use sha3::Sha3_256;
use zaun_community_protocol::command::object::{AdmissionOverrides, AdmissionPolicy};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::encoding::Writer;
use zaun_community_protocol::ids::{CommunityId, HostId, InviteId, InviteSecret, RequestId};
use zaun_community_protocol::signed::{CommunityDescriptor, HostDelegation, SignedObject};

use crate::HostSecret;
use crate::repo::{communities, invites};
use crate::service::{Ctx, HostInfo, ServiceError};

/// The command whose stored response carries an invitation secret.
const CREATE: &str = "invite.create";

/// The secret of invitation `invite` of community `c`, created by request `request`:
/// `HKDF-SHA3-256(salt = "zaun/v1/invite-secret", ikm = host secret, info = c ‖ invite ‖
/// request)`, 32 bytes.
///
/// SPEC: §8.6 asks only for 32 unpredictable bytes. Derived from the host secret
/// (`secret.key`, never the signing key) and the command's `request_id`, the secret can be
/// computed again for a retried `invite.create` (§7.3) while the idempotency record, which
/// holds that `request_id` for 24 h, keeps no secret (schema.md: only `secret_hash` is
/// stored). Without `secret.key` it is as unpredictable as a random one, and once the record
/// is gone not even the host can compute it again.
#[must_use]
pub fn derive_secret(
    secret: &HostSecret,
    c: CommunityId,
    invite: InviteId,
    request: RequestId,
) -> InviteSecret {
    let mut info = Vec::with_capacity(32 + 16 + 16);
    info.extend_from_slice(c.as_bytes());
    info.extend_from_slice(invite.as_bytes());
    info.extend_from_slice(request.as_bytes());
    let mut out = [0u8; 32];
    // 32 bytes is far below HKDF's limit (255 × 32), so `expand` cannot fail.
    let _ = SimpleHkdf::<Sha3_256>::new(Some(b"zaun/v1/invite-secret"), secret.expose_secret())
        .expand(&info, &mut out);
    let derived = InviteSecret::from_bytes(out);
    zeroize::Zeroize::zeroize(&mut out);
    derived
}

/// The response JSON of `command` as its idempotency record stores it: an `invite.create`
/// success without its `link`, which carries the secret. Anything else is unchanged.
#[must_use]
pub(crate) fn redact_response(command: &str, json: &str) -> String {
    if command != CREATE {
        return json.to_owned();
    }
    let Ok(mut env) = serde_json::from_str::<Map<String, Value>>(json) else {
        return json.to_owned();
    };
    let removed = env
        .get_mut("body")
        .and_then(Value::as_object_mut)
        .and_then(|body| body.remove("link"));
    match removed {
        Some(_) => serde_json::to_string(&env).unwrap_or_else(|_| json.to_owned()),
        None => json.to_owned(),
    }
}

/// A stored response made whole again for its replay: an `invite.create` success gets its
/// `link` back, rebuilt from the derived secret ([`derive_secret`]) once that secret's hash
/// is the invitation's. Anything else is returned as stored.
///
/// # Errors
/// SQLite errors, or a stored descriptor or delegation that does not decode.
pub(crate) fn restore_response(
    conn: &Connection,
    host: &HostInfo,
    c: CommunityId,
    request: RequestId,
    command: &str,
    json: String,
) -> Result<String, ServiceError> {
    if command != CREATE {
        return Ok(json);
    }
    let Ok(mut env) = serde_json::from_str::<Map<String, Value>>(&json) else {
        return Ok(json);
    };
    let Some(body) = env.get_mut("body").and_then(Value::as_object_mut) else {
        return Ok(json);
    };
    let Some(invite) = body
        .get("invite_id")
        .and_then(Value::as_str)
        .and_then(|s| InviteId::from_b64(s).ok())
    else {
        return Ok(json);
    };
    let secret = derive_secret(&host.secret, c, invite, request);
    let matches =
        invites::get(conn, c, invite)?.is_some_and(|r| r.secret_hash == secret_hash(&secret));
    if !matches {
        return Ok(json);
    }
    let expires_at = body.get("expires_at").and_then(Value::as_u64);
    let link = link_for(conn, host.id, c, &secret, expires_at)?;
    body.insert("link".into(), Value::from(link));
    Ok(serde_json::to_string(&env)?)
}

/// `SHA3-256("zaun/invite/v1" ‖ 0x00 ‖ secret)` (§8.6).
// SPEC: schema.md's comment names the domain "zaun/invite-secret/v1"; the normative
// specification §8.6 says "zaun/invite/v1", which is used.
#[must_use]
pub fn secret_hash(secret: &InviteSecret) -> [u8; 32] {
    let mut input = b"zaun/invite/v1\0".to_vec();
    input.extend_from_slice(secret.expose());
    content_hash(&input)
}

/// Whether invitation overrides are at least as strict as the policy (§8.6): approval
/// required where the policy requires it, periods and the activity minimum not lower, the
/// newcomer mask a superset.
pub(super) fn stricter(p: &AdmissionPolicy, o: &AdmissionOverrides) -> bool {
    o.requires_approval
        .is_none_or(|r| r || !p.requires_approval)
        && o.waiting_period_s.is_none_or(|w| w >= p.waiting_period_s)
        && o.probation_period_s
            .is_none_or(|w| w >= p.probation_period_s)
        && o.probation_activity_min
            .is_none_or(|n| n >= p.probation_activity_min)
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
    link_for(ctx.tx, ctx.host.id, c, secret, expires_at)
}

/// [`link`] outside a command.
fn link_for(
    conn: &Connection,
    host_id: HostId,
    c: CommunityId,
    secret: &InviteSecret,
    expires_at: Option<u64>,
) -> Result<String, ServiceError> {
    let rec = communities::get(conn, c)?
        .ok_or_else(|| ServiceError::Internal("community missing".into()))?;
    let bad =
        |e: zaun_community_protocol::encoding::DecodeError| ServiceError::Internal(e.to_string());
    let d = CommunityDescriptor::decode_unverified(&rec.descriptor).map_err(bad)?;
    let g = HostDelegation::decode_unverified(&rec.delegation).map_err(bad)?;
    let mut w = Writer::new();
    w.u8(1);
    w.fixed(c.as_bytes());
    w.fixed(host_id.as_bytes());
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
