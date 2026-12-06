//! `migration.reauth` (specification §13 `migration.*`; migration.md, "Members
//! re-authenticating at the new host"): a member of a community this host took over binds a
//! new connection to its existing `MemberId` by proving its member key.

use rusqlite::params;
use zaun_community_protocol::command::invite::Admitted;
use zaun_community_protocol::command::migration::Reauth;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::signed::{
    CommunityDescriptor, MemberReauth, ReauthExpectation, SignedObject,
};

use crate::repo::members::state as member_state;
use crate::repo::{communities, connections, delivery, members};
use crate::service::common::views;
use crate::service::invites::join::cursors;
use crate::service::{Ctx, Handled, ServiceError, ok};

/// How long a bound connection must have gone unseen (no hello) before `migration.reauth`
/// replaces it: 30 days. A member whose old connection died without the host noticing (a
/// reinstalled client, a lost device) is otherwise refused for good (§8.9).
pub const REAUTH_STALE_MS: u64 = 30 * 24 * 3_600_000;

/// Verifies the `MemberReauth` under the command's member key for this host, the epoch it
/// operates the community under and the connection's challenge; refuses banned and departed
/// keys and a member whose connection here was seen within [`REAUTH_STALE_MS`]; binds the
/// connection, unbinding and closing a staler one.
///
/// The response's `cursors` are the member's acknowledged member-stream position and its
/// channel floors: the client keeps its own cursors and resumes from them (§10.3).
///
/// # Errors
/// `BAD_REQUEST{community_id}`, `NOT_FOUND` (not operated here, unknown key, or a member that
/// left), `INVALID_SIGNATURE{reauth}`, `BANNED`, `CONFLICT{already_bound}` (a connection seen
/// within 30 days), `INTERNAL`.
pub fn reauth(ctx: &mut Ctx<'_>, body: &Reauth) -> Handled {
    let c = ctx
        .envelope
        .community_id
        .ok_or_else(|| ErrorBody::bad_request(Some("community_id")))?;
    let now = ctx.now_ms;
    let rec = communities::get(ctx.tx, c)?
        .filter(|r| r.operating(now))
        .ok_or_else(ErrorBody::not_found)?;
    let challenge = ctx
        .session
        .challenge
        .ok_or_else(|| ErrorBody::invalid_signature("reauth"))?;
    // The stored descriptor was verified when accepted: one that does not decode is a
    // corrupt row (`INTERNAL`), never a reason to accept any suite (§3.3).
    let min_suite = CommunityDescriptor::decode_unverified(&rec.descriptor)
        .map_err(|e| ServiceError::Internal(e.to_string()))?
        .min_suite;
    let expected = ReauthExpectation {
        community_id: c,
        host_id: ctx.host.id,
        delegation_epoch: rec.delegation_epoch,
        host_challenge: challenge,
    };
    MemberReauth::verify_for_host(&body.reauth, &body.member_public_key, &expected, min_suite)
        .map_err(|_| ErrorBody::invalid_signature("reauth"))?;
    let hash = content_hash(body.member_public_key.as_bytes());
    if member_state::is_banned(ctx.tx, c, &hash, now)? {
        return Err(ErrorBody::banned().into());
    }
    let m = member_state::by_key_hash(ctx.tx, c, &hash)?.ok_or_else(ErrorBody::not_found)?;
    let member = members::get(ctx.tx, c, m)?.ok_or_else(ErrorBody::not_found)?;
    match member.state {
        S::Banned => return Err(ErrorBody::banned().into()),
        S::Left => return Err(ErrorBody::not_found().into()),
        S::Pending | S::Probation | S::Active | S::Suspended => {}
    }
    if let Some((old, seen)) = connections::bound_seen(ctx.tx, c, m)? {
        if old == ctx.session.conn_id || now.saturating_sub(seen) <= REAUTH_STALE_MS {
            return Err(ErrorBody::conflict(Reason::AlreadyBound).into());
        }
        // `connections::bind` deletes its row; the connection itself closes after commit.
        ctx.changes.replaced = Some(old);
    }
    delivery::create(ctx.tx, c, m)?;
    connections::bind(ctx.tx, ctx.session.conn_id, c, m, now)?;
    // A new session on this host: `none` channels start at the head (§10.6).
    delivery::start_none_sessions(ctx.tx, c, m)?;
    ctx.changes.bind = Some((c, m));
    ctx.changes.consume_challenge = true;
    let mut start = cursors(ctx, c, m)?;
    start.member = ctx.tx.query_row(
        "SELECT acked_member_seq FROM delivery_state WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
        |r| r.get::<_, i64>(0).map(|v| u64::try_from(v).unwrap_or(0)),
    )?;
    let (descriptor, delegation) = views::pair_unless_held(&rec, ctx.session.held_pair);
    ok(&Admitted {
        community_id: c,
        member_id: m,
        state: member.state,
        descriptor,
        delegation,
        cursors: start,
    })
}
