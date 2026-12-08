//! `membership.request` (specification §8.9, §6.1): admission without an invitation, when
//! the community has open admission. Same checks as `invite.redeem`; the pipeline applies the
//! rate limits and the pending cap before anything persists.

use zaun_community_protocol::command::invite::Admitted;
use zaun_community_protocol::command::membership::Request;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::LockdownRestrictions as L;
use zaun_community_protocol::signed::{
    AdmissionMode, CommunityDescriptor, MemberKeyRegistration, Purpose, RegistrationExpectation,
    SignedObject,
};

use crate::prelude::*;
use crate::repo::members::{MemberRecord, state as member_state};
use crate::repo::{admission, communities, connections, counters, delivery, members, rejections};
use crate::service::channels::view::grant_floors;
use crate::service::common::views;
use crate::service::invites::join::cursors;
use crate::service::lockdown::query::active_restrictions;
use crate::service::membership::{queue, view};

/// Admits the requester: verifies the purpose-3 registration, refuses closed admission,
/// banned keys and paused joins with one code (`ADMISSION_CLOSED`, §11), decides the state
/// (`pending` / `probation` / `active`), gives floors and binds the connection.
///
/// # Errors
/// `ADMISSION_CLOSED`, `INVALID_SIGNATURE`, `CONFLICT{already_member}`, `BAD_REQUEST`,
/// `INTERNAL`.
pub fn request(ctx: &mut Ctx<'_>, body: &Request) -> Handled {
    let c = ctx
        .envelope
        .community_id
        .ok_or_else(|| ErrorBody::bad_request(Some("community_id")))?;
    let now = ctx.now_ms;
    // SPEC: an unknown or inactive community answers `ADMISSION_CLOSED`, so the command is
    // not an oracle for which communities this host serves.
    let rec = communities::get(ctx.tx, c)?
        .filter(|r| r.operating(now))
        .ok_or_else(ErrorBody::admission_closed)?;
    let d = CommunityDescriptor::decode_unverified(&rec.descriptor)
        .map_err(|e| ServiceError::Internal(e.to_string()))?;
    let mode = d.admission_summary.mode;
    if mode == AdmissionMode::InvitationOnly {
        return Err(ErrorBody::admission_closed().into());
    }
    let challenge = ctx
        .session
        .challenge
        .ok_or_else(|| ErrorBody::invalid_signature("registration"))?;
    let expected = RegistrationExpectation {
        purpose: Purpose::MembershipRequest,
        community_id: c,
        host_id: ctx.host.id,
        host_challenge: challenge,
    };
    MemberKeyRegistration::verify_for_host(
        &body.registration,
        &body.member_public_key,
        &expected,
        d.min_suite,
    )
    .map_err(|_| ErrorBody::invalid_signature("registration"))?;
    let key = body.member_public_key.as_bytes().to_vec();
    let hash = content_hash(&key);
    let lockdown = active_restrictions(ctx.tx, c, now)?;
    // A ban, a rejection's cooldown (S9) and paused joins answer alike: not an oracle.
    if member_state::is_banned(ctx.tx, c, &hash, now)?
        || rejections::cooling_down(ctx.tx, c, &hash, now)?
        || lockdown.contains(L::PAUSE_JOINS)
    {
        return Err(ErrorBody::admission_closed().into());
    }
    let existing = member_state::by_key_hash(ctx.tx, c, &hash)?;
    if let Some(m) = existing
        && members::get(ctx.tx, c, m)?.map(|r| r.state) != Some(S::Left)
    {
        return Err(ErrorBody::conflict(Reason::AlreadyMember).into());
    }
    let policy = admission::get(ctx.tx, c)?
        .ok_or_else(|| ServiceError::Internal("no admission policy".into()))?;
    let approval = policy.requires_approval
        || mode == AdmissionMode::ApprovalRequired
        || lockdown.contains(L::REQUIRE_APPROVAL);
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
    if !approval {
        member.joined_at = Some(now);
        member.state = if policy.probation_period_s > 0 {
            S::Probation
        } else {
            S::Active
        };
        member.probation_until = (member.state == S::Probation)
            .then(|| now.saturating_add(policy.probation_period_s.saturating_mul(1000)));
    }
    if existing.is_some() {
        member_state::readmit(ctx.tx, c, &member, &key)?;
    } else {
        members::insert(ctx.tx, c, &member, &key)?;
    }
    counters::create_member(ctx.tx, c, member_id)?;
    delivery::create(ctx.tx, c, member_id)?;
    connections::bind(ctx.tx, ctx.session.conn_id, c, member_id, now)?;
    ctx.changes.bind = Some((c, member_id));
    ctx.changes.consume_challenge = true;
    if let Some(found) = automod {
        found.act(ctx, c, member_id)?;
    }
    if approval {
        let ttl = policy.pending_ttl_s.saturating_mul(1000);
        member_state::request(ctx.tx, c, member_id, None, now, now.saturating_add(ttl))?;
        if let Some(note) = &body.note {
            queue::set_note(ctx.tx, c, member_id, note)?;
        }
        let mut object = view::moderated(ctx.tx, c, &member)?;
        object.note.clone_from(&body.note);
        ctx.emit_member(
            &Audience::Permission(Permissions::APPROVE_MEMBERS),
            &Event::MembershipRequested(object),
        )?;
    } else {
        joined(ctx, c, member_id)?;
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

/// Floors for every visible channel and `member.joined` (live) to the other members.
fn joined(ctx: &mut Ctx<'_>, c: CommunityId, m: MemberId) -> Result<(), ServiceError> {
    let actor = Actor::load(ctx.tx, c, m, ctx.now_ms)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    grant_floors(ctx.tx, &actor, ctx.now_ms)?;
    let object = views::member(ctx.tx, c, &actor.member, false)?;
    ctx.emit_live(
        Audience::Admitted { except: Some(m) },
        &Event::MemberJoined(object),
    )
}
