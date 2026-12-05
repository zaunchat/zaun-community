//! `invite.redeem` (specification §8.6, §4.4, §6.4; `schema.md` "Invitation redemption is one
//! transaction").

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::invite::{Admitted, Redeem};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::MemberId;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::LockdownRestrictions as L;
use zaun_community_protocol::signed::{
    CommunityDescriptor, MemberKeyRegistration, Purpose, RegistrationExpectation, SignedObject,
};

use super::chan::grant_floors;
use super::invite_join::{apply_default_roles, cursors};
use super::invite_link::secret_hash;
use super::{Actor, Audience, Ctx, Handled, ServiceError, ok, views};
use crate::repo::communities::{self, CommunityState};
use crate::repo::invites::{self};
use crate::repo::members::MemberRecord;
use crate::repo::{admission, audit, connections, counters, delivery, member_state, members};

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
        .filter(|r| r.state == CommunityState::Active)
        .ok_or_else(ErrorBody::invite_invalid)?;
    let invite = invites::by_secret(ctx.tx, c, &secret_hash(&body.invite_secret))?
        .filter(|i| i.usable(now))
        .ok_or_else(ErrorBody::invite_invalid)?;
    let challenge = ctx
        .session
        .challenge
        .ok_or_else(|| ErrorBody::invalid_signature("registration"))?;
    let min_suite =
        CommunityDescriptor::decode_unverified(&rec.descriptor).map_or(1, |d| d.min_suite);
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
    let existing = member_state::by_key_hash(ctx.tx, c, &hash)?;
    if let Some(m) = existing {
        let state = members::get(ctx.tx, c, m)?.map(|r| r.state);
        if state != Some(S::Left) {
            return Err(ErrorBody::conflict(Reason::AlreadyMember).into());
        }
    }
    let policy = admission::get(ctx.tx, c)?
        .ok_or_else(|| ServiceError::Internal("no admission policy".into()))?;
    let forced = lockdown.is_some_and(|r| r.contains(L::REQUIRE_APPROVAL));
    let approval =
        (policy.requires_approval || invite.requires_approval || forced) && !invite.pre_approved;
    let member_id = match existing {
        Some(m) => m,
        None => ctx.new_id(MemberId::random)?,
    };
    let mut member = MemberRecord::pending(member_id, key, hash, now);
    member.nickname = Some(body.profile.display_name.clone());
    member.invited_by_invite = Some(invite.invite_id);
    member.sponsor_member_id = invite.sponsored.then_some(invite.created_by);
    if !approval {
        member.joined_at = Some(now);
        member.state = if policy.probation_period_s > 0 {
            S::Probation
        } else {
            S::Active
        };
        member.probation_until = (member.state == S::Probation)
            .then(|| now.saturating_add(policy.probation_period_s * 1000));
    }
    if existing.is_some() {
        member_state::readmit(ctx.tx, c, &member)?;
    } else {
        members::insert(ctx.tx, c, &member)?;
    }
    invites::add_use(ctx.tx, c, invite.invite_id)?;
    counters::create_member(ctx.tx, c, member_id)?;
    delivery::create(ctx.tx, c, member_id)?;
    connections::bind(ctx.tx, ctx.session.conn_id, c, member_id, now)?;
    ctx.changes.bind = Some((c, member_id));
    ctx.changes.consume_challenge = true;
    if approval {
        let expires = now.saturating_add(policy.pending_ttl_s.saturating_mul(1000));
        member_state::request(ctx.tx, c, member_id, Some(invite.invite_id), now, expires)?;
        // As `membership.request`: approvers see the state and how it was admitted.
        let object = super::membership::moderated(ctx.tx, c, &member)?;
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
