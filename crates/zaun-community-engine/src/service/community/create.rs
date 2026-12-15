//! `community.create` (specification §8.1, §4.3, §4.4).

use zaun_community_protocol::command::community::{Create, Created};
use zaun_community_protocol::command::object::{
    ChannelCursor, CommunityProfile, Cursors, ReviewFailure,
};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::DescriptorHash;
use zaun_community_protocol::model::MembershipState;
use zaun_community_protocol::signed::{
    MemberKeyRegistration, Purpose, RegistrationExpectation, Scopes, ValidPair, validate_pair,
};

use crate::prelude::*;
use crate::repo::communities::{CommunityRecord, CommunityState};
use crate::repo::members::MemberRecord;
use crate::repo::{
    admission, channels, communities, connections, counters, delivery, members, roles,
};
use crate::service::common::defaults;
use crate::service::community::setup::{
    creation_allowed, everyone, general_channel, validity_object,
};

/// Verifies the owner's signed pair for this host, applies the creation policy and creates the
/// community: owner member, `@everyone`, a `general` text channel, counters, and the binding.
///
/// # Errors
/// `BAD_REQUEST`, `INVALID_SIGNATURE`, `HOST_NOT_AUTHORIZED`, `FORBIDDEN` (creation policy),
/// `CONFLICT{already_hosted}`, `INTERNAL`.
pub fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    let c = ctx
        .envelope
        .community_id
        .ok_or_else(|| ErrorBody::bad_request(Some("community_id")))?;
    let pair = validate_pair(
        &c,
        &body.descriptor,
        &body.delegation,
        &[],
        None,
        ctx.now_ms,
    )
    .map_err(|e| ErrorBody::invalid_signature(validity_object(e)))?;
    check_pair(ctx, &pair, body)?;
    let challenge = ctx
        .session
        .challenge
        .ok_or_else(|| ErrorBody::invalid_signature("registration"))?;
    let expected = RegistrationExpectation {
        purpose: Purpose::CreateCommunity,
        community_id: c,
        host_id: ctx.host.id,
        host_challenge: challenge,
    };
    let d = pair.descriptor().object();
    MemberKeyRegistration::verify_for_host(
        &body.registration,
        &body.member_public_key,
        &expected,
        d.min_suite,
    )
    .map_err(|_| ErrorBody::invalid_signature("registration"))?;
    if !creation_allowed(&ctx.host.creation, c) {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    if communities::get(ctx.tx, c)?.is_some() {
        return Err(ErrorBody::conflict(Reason::AlreadyHosted).into());
    }
    let owner = ctx.new_id(MemberId::random)?;
    let general = ctx.new_id(ChannelId::random)?;
    let now = ctx.now_ms;
    let g = pair.delegation();
    let profile = CommunityProfile {
        system_channel_id: Some(general),
        default_slowmode_s: 0,
        review_failure: ReviewFailure::Open,
        icon: None,
        banner: None,
        banner_focus: None,
    };
    let rec = CommunityRecord {
        descriptor: pair.descriptor().bytes().to_vec(),
        descriptor_sig: pair.descriptor().signature().as_bytes().to_vec(),
        revision: d.revision,
        delegation: g.bytes().to_vec(),
        delegation_sig: g.signature().as_bytes().to_vec(),
        delegation_epoch: g.object().epoch,
        delegation_expires_at: g.object().expires_at,
        owner_member_id: Some(owner),
        state: CommunityState::Active,
        settings: serde_json::to_string(&profile)?,
        created_at: now,
    };
    communities::insert(ctx.tx, c, &rec)?;
    communities::insert_history(ctx.tx, c, &rec, now)?;
    let key = body.member_public_key.as_bytes().to_vec();
    let mut member = MemberRecord::pending(owner, content_hash(&key), now);
    member.state = MembershipState::Active;
    member.joined_at = Some(now);
    member.nickname = Some(body.profile.display_name.clone());
    members::insert(ctx.tx, c, &member, &key)?;
    roles::insert(ctx.tx, c, &everyone(now))?;
    admission::insert(
        ctx.tx,
        c,
        &defaults::policy(d.admission_summary),
        owner,
        now,
    )?;
    channels::insert(ctx.tx, c, &general_channel(general, now))?;
    counters::create_channel(ctx.tx, c, general)?;
    counters::create_member(ctx.tx, c, owner)?;
    delivery::create(ctx.tx, c, owner)?;
    delivery::set_floor(ctx.tx, c, owner, general, 1, 0, now)?;
    connections::bind(ctx.tx, ctx.session.conn_id, c, owner, now)?;
    ctx.changes.bind = Some((c, owner));
    ctx.changes.consume_challenge = true;
    // The creator sent the pair: later responses leave it out (§6.2).
    ctx.changes.held_pair = Some(DescriptorHash::from_bytes(content_hash(
        &body.descriptor.bytes,
    )));
    ok(&Created {
        community_id: c,
        member_id: owner,
        cursors: Cursors {
            member: 0,
            channels: vec![ChannelCursor {
                channel_id: general,
                seq: 0,
            }],
        },
    })
}

/// §8.1: the delegation names this host and key with every v1 scope, revision 1, and the
/// owner binding is the registering key, which is not the root key.
fn check_pair(ctx: &Ctx<'_>, pair: &ValidPair, body: &Create) -> Result<(), ServiceError> {
    let g = pair.delegation().object();
    // SPEC: §8.1 does not name the error for a delegation to another host or without the v1
    // scopes; `HOST_NOT_AUTHORIZED` ("no valid delegation for the community") is used.
    if g.host_id != ctx.host.id
        || g.host_public_key != ctx.host.public
        || !g.grants(Scopes::V1_HOST)
    {
        return Err(ErrorBody::host_not_authorized().into());
    }
    let d = pair.descriptor().object();
    if d.revision != 1 {
        return Err(ErrorBody::bad_request(Some("descriptor")).into());
    }
    // The owner binding (ADR-0005): only the key the root signed may become the owner.
    // SPEC: §8.1 names no error for a mismatch; `BAD_REQUEST{member_public_key}` is used.
    // SPEC: §3.5 gives each key one role, but §8.1 does not say a root key may not also be
    // the owner's member key; it is refused with the same error.
    if d.owner_member_key != body.member_public_key || d.owner_member_key == d.root_public_key {
        return Err(ErrorBody::bad_request(Some("member_public_key")).into());
    }
    Ok(())
}
