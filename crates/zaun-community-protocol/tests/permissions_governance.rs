//! Governance rules of the spec-review round: role overrides when granting (F2), the unban
//! rank (S4) and the moderators' exemption from `restrict_expensive` (S11).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::{ChannelKind, MembershipState as S};
use zaun_community_protocol::permissions::invites::{InviteCreation, InviteRequest, invite_create};
use zaun_community_protocol::permissions::{
    ChannelOverride, Denial, Grant, Lockdown, LockdownRestrictions as LR, Party, Refusal, Top,
    invites, members, roles,
};

fn hierarchy() -> Refusal {
    Refusal::Forbidden(Denial::hierarchy())
}

/// A role holding nothing community-wide whose override allows `VIEW_CHANNEL` in a channel
/// where the actor (`chp`) cannot see.
fn opens_hidden_channel(chp: P) -> [ChannelOverride; 1] {
    [ChannelOverride {
        allow: P::VIEW_CHANNEL | P::SEND_MESSAGES,
        deny: P::empty(),
        kind: ChannelKind::Text,
        chp,
    }]
}

#[test]
fn a_role_whose_override_opens_a_channel_the_actor_cannot_see_is_not_assignable() {
    let (a, me) = (party(1, 5), party(1, 5));
    let cp = P::MANAGE_ROLES | P::VIEW_CHANNEL | P::SEND_MESSAGES;
    let hidden = opens_hidden_channel(P::empty());
    let grant = Grant {
        role: role(3, P::empty(), 2),
        overrides: &hidden,
    };
    // Assigning it to oneself (or anyone) is refused; removal is not checked.
    let err = roles::member_role_change(&a, cp, &me, &grant, true);
    assert_eq!(err, Err(hierarchy()));
    assert_eq!(
        roles::member_role_change(&a, cp, &me, &grant, false),
        Ok(())
    );
    // Where the actor sees and sends, the same role is assignable.
    let seen = opens_hidden_channel(P::VIEW_CHANNEL | P::SEND_MESSAGES);
    let fine = Grant {
        overrides: &seen,
        ..grant
    };
    assert_eq!(roles::member_role_change(&a, cp, &me, &fine, true), Ok(()));
    // A deny counts as well: denying a bit one does not hold is an edit of it.
    let deny = [ChannelOverride {
        allow: P::empty(),
        deny: P::MANAGE_MESSAGES,
        kind: ChannelKind::Text,
        chp: P::VIEW_CHANNEL,
    }];
    let denying = Grant {
        overrides: &deny,
        ..grant
    };
    assert_eq!(
        roles::member_role_change(&a, cp, &me, &denying, true),
        Err(hierarchy())
    );
}

#[test]
fn owner_and_administrators_may_grant_any_override() {
    let hidden = opens_hidden_channel(P::empty());
    let grant = Grant {
        role: role(3, P::empty(), 2),
        overrides: &hidden,
    };
    let me = party(1, 5);
    let admin = Party {
        is_admin: true,
        ..me
    };
    let cp = P::MANAGE_ROLES;
    assert_eq!(
        roles::member_role_change(&admin, cp, &me, &grant, true),
        Ok(())
    );
    let owner = owner_party(9);
    assert_eq!(
        roles::member_role_change(&owner, cp, &me, &grant, true),
        Ok(())
    );
}

#[test]
fn invitation_and_approval_default_roles_check_overrides_too() {
    let a = party(1, 5);
    let cp = P::MANAGE_ROLES | P::CREATE_INVITE | P::APPROVE_MEMBERS;
    let hidden = opens_hidden_channel(P::empty());
    let grants = [Grant {
        role: role(3, P::empty(), 2),
        overrides: &hidden,
    }];
    let req = InviteRequest {
        rule: InviteCreation::Permission,
        default_roles: &grants,
        requires_approval: false,
        pre_approved: false,
        overrides_stricter: true,
    };
    assert_eq!(invite_create(&a, S::Active, cp, &req), Err(hierarchy()));
    assert_eq!(invites::redeemable_roles(&a, cp, &grants).count(), 0);
    let t = party(2, 0);
    assert_eq!(
        members::approve(&a, cp, &t, S::Pending, &grants),
        Err(hierarchy())
    );
}

#[test]
fn unban_needs_a_top_position_above_the_banning_actor() {
    // Banned by a moderator at position 5.
    let banned_by = Top::Position(5);
    assert_eq!(members::unban(&party(1, 4), banned_by), Err(hierarchy()));
    assert_eq!(members::unban(&party(1, 5), banned_by), Err(hierarchy()));
    assert_eq!(members::unban(&party(1, 6), banned_by), Ok(()));
    // The owner's bans are lifted only by the owner, who lifts any.
    assert_eq!(members::unban(&party(1, 99), Top::Owner), Err(hierarchy()));
    assert_eq!(members::unban(&owner_party(9), Top::Owner), Ok(()));
    assert_eq!(members::unban(&owner_party(9), banned_by), Ok(()));
}

#[test]
fn restrict_expensive_does_not_bind_ban_or_safety_moderators() {
    let l = Lockdown {
        restrictions: LR::RESTRICT_EXPENSIVE,
        expires_at_ms: NOW + 1,
        newcomer_window_ms: 0,
    };
    assert!(l.limits_expensive(false, P::KICK_MEMBERS | P::MANAGE_REPORTS, NOW));
    assert!(!l.limits_expensive(false, P::BAN_MEMBERS, NOW));
    assert!(!l.limits_expensive(false, P::MANAGE_SAFETY, NOW));
    assert!(!l.limits_expensive(true, P::empty(), NOW));
    assert!(!l.limits_expensive(false, P::empty(), NOW + 1));
}

#[test]
fn only_the_bits_that_apply_to_the_channel_kind_are_compared() {
    let a = party(1, 5);
    let cp = P::MANAGE_ROLES | P::VIEW_CHANNEL | P::SEND_MESSAGES;
    // A category's override allowing a text bit (for its synced children): the category's
    // own chp never holds it, the children are checked as channels of their own.
    let category = [ChannelOverride {
        allow: P::VIEW_CHANNEL | P::SEND_MESSAGES,
        deny: P::empty(),
        kind: ChannelKind::Category,
        chp: P::VIEW_CHANNEL,
    }];
    let grant = Grant {
        role: role(3, P::empty(), 2),
        overrides: &category,
    };
    assert_eq!(roles::member_role_change(&a, cp, &a, &grant, true), Ok(()));
    // A hidden category still refuses: VIEW_CHANNEL applies to it.
    let hidden = [ChannelOverride {
        chp: P::empty(),
        ..category[0]
    }];
    let grant = Grant {
        overrides: &hidden,
        ..grant
    };
    assert_eq!(
        roles::member_role_change(&a, cp, &a, &grant, true),
        Err(hierarchy())
    );
}
