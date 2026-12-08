//! `invite.redeem` (specification §8.6, §4.4, §6.4; `schema.md` "Invitation redemption is one
//! transaction").

use zaun_community_protocol::command::invite::{Admitted, Redeem};
use zaun_community_protocol::command::object::AdmissionOverrides;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::LockdownRestrictions as L;
use zaun_community_protocol::signed::{
    CommunityDescriptor, MemberKeyRegistration, Purpose, RegistrationExpectation, SignedObject,
};

use crate::prelude::*;
use crate::repo::invites::InviteRecord;
use crate::repo::members::{AdmissionOverride, MemberRecord, state as member_state};
use crate::repo::{
    admission, audit, communities, connections, counters, delivery, invites, members, rejections,
};
use crate::service::channels::view::grant_floors;
use crate::service::common::views;
use crate::service::invites::join::{apply_default_roles, cursors};
use crate::service::invites::link::secret_hash;

/// Admits the holder of a valid invitation: verifies its member-key registration, refuses
/// banned keys and paused admission, decides the state (`pending` / `probation` / `active`),
/// applies the default roles the issuer can still assign, gives floors, binds the connection.
///
/// # Errors
/// `INVITE_INVALID` (unknown, expired, revoked, exhausted, banned: one code),
/// `ADMISSION_CLOSED`, `INVALID_SIGNATURE`, `CONFLICT{already_member}`, `BAD_REQUEST`,
/// `INTERNAL`.
pub fn redeem(ctx: &mut Ctx<'_>, body: &Redeem) -> Handled {
    let c = ctx
        .envelope
        .community_id
        .ok_or_else(|| ErrorBody::bad_request(Some("community_id")))?;
    let now = ctx.now_ms;
    let rec = communities::get(ctx.tx, c)?
        .filter(|r| r.operating(now))
        .ok_or_else(ErrorBody::invite_invalid)?;
    let invite = invites::by_secret(ctx.tx, c, &secret_hash(&body.invite_secret))?
        .filter(|i| i.usable(now))
        .ok_or_else(ErrorBody::invite_invalid)?;
    let challenge = ctx
        .session
        .challenge
        .ok_or_else(|| ErrorBody::invalid_signature("registration"))?;
    // The stored descriptor was verified when accepted: one that does not decode is a
    // corrupt row (`INTERNAL`), never a reason to accept any suite (§3.3).
    let min_suite = CommunityDescriptor::decode_unverified(&rec.descriptor)
        .map_err(|e| ServiceError::Internal(e.to_string()))?
        .min_suite;
    let expected = RegistrationExpectation {
        purpose: Purpose::JoinByInvitation,
        community_id: c,
        host_id: ctx.host.id,
        host_challenge: challenge,
    };
    MemberKeyRegistration::verify_for_host(
        &body.registration,
        &body.member_public_key,
        &expected,
        min_suite,
    )
    .map_err(|_| ErrorBody::invalid_signature("registration"))?;
    let key = body.member_public_key.as_bytes().to_vec();
    let hash = content_hash(&key);
    if member_state::is_banned(ctx.tx, c, &hash, now)? {
        return Err(ErrorBody::invite_invalid().into());
    }
    let lockdown = audit::active_lockdown(ctx.tx, c, now)?.map(|(l, _)| l.restrictions);
    if lockdown.is_some_and(|r| r.intersects(L::PAUSE_JOINS | L::DISABLE_INVITE_REDEEM)) {
        return Err(ErrorBody::admission_closed().into());
    }
    // S9: a rejected key waits out its cooldown, answered as a closed admission.
    if rejections::cooling_down(ctx.tx, c, &hash, now)? {
        return Err(ErrorBody::admission_closed().into());
    }
    let existing = member_state::by_key_hash(ctx.tx, c, &hash)?;
    if let Some(m) = existing {
        let state = members::get(ctx.tx, c, m)?.map(|r| r.state);
        if state != Some(S::Left) {
            return Err(ErrorBody::conflict(Reason::AlreadyMember).into());
        }
    }
    let policy = admission::get(ctx.tx, c)?
        .ok_or_else(|| ServiceError::Internal("no admission policy".into()))?;
    // The invitation's stricter settings (§8.6); a stored value that does not parse fails
    // closed.
    let overrides = serde_json::from_str::<AdmissionOverrides>(&invite.admission_overrides)
        .map_err(|e| ServiceError::Internal(format!("admission_overrides: {e}")))?;
    let forced = lockdown.is_some_and(|r| r.contains(L::REQUIRE_APPROVAL));
    let wanted = policy.requires_approval
        || invite.requires_approval
        || overrides.requires_approval == Some(true);
    // A lockdown's `require_approval` wins over everything (§8.10); otherwise a
    // `pre_approved` invitation skips the queue only while its issuer may still approve
    // members (permissions §4.7).
    let approval = forced || (wanted && !pre_approval_holds(ctx, c, &invite)?);
    let member_id = match existing {
        Some(m) => m,
        None => ctx.new_id(MemberId::random)?,
    };
    let mut member = MemberRecord::pending(member_id, hash, now);
    member.nickname = Some(body.profile.display_name.clone());
    // AutoMod (§8.17): a name a blocking rule matches is replaced, never the join refused.
    let automod = crate::service::automod::check::join(ctx, c, &body.profile.display_name)?;
    if automod.as_ref().is_some_and(|a| a.renames()) {
        member.nickname = Some(crate::service::automod::check::fallback_name(member_id));
    }
    member.invited_by_invite = Some(invite.invite_id);
    member.sponsor_member_id = invite.sponsored.then_some(invite.created_by);
    // Kept with the member, so they bind it at approval, in the resolver and the timers,
    // even after the invitation is gone.
    member.admission = AdmissionOverride {
        waiting_s: overrides.waiting_period_s,
        probation_s: overrides.probation_period_s,
        activity_min: overrides.probation_activity_min,
        newcomer: overrides.newcomer_restrictions,
    };
    if !approval {
        let probation_s = member.admission.probation_s(policy.probation_period_s);
        member.joined_at = Some(now);
        member.state = if probation_s > 0 {
            S::Probation
        } else {
            S::Active
        };
        member.probation_until = (member.state == S::Probation)
            .then(|| now.saturating_add(probation_s.saturating_mul(1000)));
    }
    if existing.is_some() {
        member_state::readmit(ctx.tx, c, &member, &key)?;
    } else {
        members::insert(ctx.tx, c, &member, &key)?;
    }
    invites::add_use(ctx.tx, c, invite.invite_id)?;
    counters::create_member(ctx.tx, c, member_id)?;
    delivery::create(ctx.tx, c, member_id)?;
    connections::bind(ctx.tx, ctx.session.conn_id, c, member_id, now)?;
    ctx.changes.bind = Some((c, member_id));
    ctx.changes.consume_challenge = true;
    // Once bound: the event's community and actor are the new member's.
    ctx.emit_member(
        &Audience::Permission(Permissions::MANAGE_INVITES),
        &Event::InviteUsed(zaun_community_protocol::event::InviteUsed {
            invite_id: invite.invite_id,
            member_id,
        }),
    )?;
    if let Some(found) = automod {
        found.act(ctx, c, member_id)?;
    }
    if approval {
        let expires = now.saturating_add(policy.pending_ttl_s.saturating_mul(1000));
        member_state::request(ctx.tx, c, member_id, Some(invite.invite_id), now, expires)?;
        // As `membership.request`: approvers see the state and how it was admitted.
        let object = crate::service::membership::moderated(ctx.tx, c, &member)?;
        ctx.emit_member(
            &Audience::Permission(Permissions::APPROVE_MEMBERS),
            &Event::MembershipRequested(object),
        )?;
    } else {
        apply_default_roles(ctx, c, member_id, &invite)?;
        let actor = Actor::load(ctx.tx, c, member_id, now)?
            .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
        grant_floors(ctx.tx, &actor, now)?;
        let joined = views::member(ctx.tx, c, &actor.member, false)?;
        ctx.emit_live(
            Audience::Admitted {
                except: Some(member_id),
            },
            &Event::MemberJoined(joined),
        )?;
    }
    let (descriptor, delegation) = views::pair_unless_held(&rec, ctx.session.held_pair);
    let cursors = cursors(ctx, c, member_id)?;
    ok(&Admitted {
        community_id: c,
        member_id,
        state: member.state,
        descriptor,
        delegation,
        cursors,
    })
}

/// Whether `invite`'s `pre_approved` still counts: its issuer is admitted and holds
/// `APPROVE_MEMBERS` now (or is the owner).
// SPEC: permissions §4.7 calls pre-approval "the issuer exercising its own authority"; like
// default roles, that authority is re-checked at redemption, so an issuer who lost it no
// longer lets members skip the queue.
fn pre_approval_holds(
    ctx: &Ctx<'_>,
    c: CommunityId,
    invite: &InviteRecord,
) -> Result<bool, ServiceError> {
    if !invite.pre_approved {
        return Ok(false);
    }
    let Some(issuer) = Actor::load(ctx.tx, c, invite.created_by, ctx.now_ms)? else {
        return Ok(false);
    };
    let cp = issuer.resolver(ctx.now_ms).community();
    Ok(issuer.state().is_admitted() && (issuer.is_owner || cp.has(Permissions::APPROVE_MEMBERS)))
}
