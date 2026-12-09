//! Steps 1–6 of permissions.md §3 and the conflict rules of §3.2.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::permissions_fixture as fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::ChannelKind;
use zaun_community_protocol::permissions::{ALL, all_in, applicable};

#[test]
fn owner_has_everything_applicable_in_every_kind() {
    let deny_all = [ov_member(1, P::empty(), P::CHANNEL_SCOPED)];
    for kind in [ChannelKind::Category, ChannelKind::Text, ChannelKind::Voice] {
        let ch = chan(kind, &deny_all);
        assert_eq!(chp(owner(1), &ctx(P::empty()), &ch), all_in(kind));
    }
    assert_eq!(cp(owner(1), &ctx(P::empty())), ALL);
}

#[test]
fn administrator_gets_all_and_overrides_cannot_take_it_away() {
    let roles = [role(1, P::ADMINISTRATOR, 1)];
    let ovs = [
        ov_role(1, P::empty(), P::VIEW_CHANNEL),
        ov_member(2, P::empty(), P::SEND_MESSAGES),
    ];
    let c = ctx(P::empty());
    // Every bit but `MANAGE_BOTS`, which the owner hands out separately (§3, H6).
    assert_eq!(cp(subject(2, &roles), &c), ALL - P::MANAGE_BOTS);
    assert_eq!(
        chp(subject(2, &roles), &c, &text(&ovs)),
        all_in(ChannelKind::Text) - P::MANAGE_BOTS
    );
}

#[test]
fn administrator_holds_manage_bots_only_when_a_role_gives_it() {
    let c = ctx(P::empty());
    let given = [role(1, P::ADMINISTRATOR, 2), role(3, P::MANAGE_BOTS, 1)];
    assert_eq!(cp(subject(2, &given), &c), ALL);
    assert_eq!(
        chp(subject(2, &given), &c, &text(&[])),
        all_in(ChannelKind::Text)
    );
    // From @everyone too.
    let admin = [role(1, P::ADMINISTRATOR, 1)];
    assert_eq!(cp(subject(2, &admin), &ctx(P::MANAGE_BOTS)), ALL);
    // A plain holder gets just the bit; the owner always holds it.
    let plain = [role(3, P::MANAGE_BOTS, 1)];
    assert!(cp(subject(2, &plain), &c).contains(P::MANAGE_BOTS));
    assert!(cp(owner(1), &c).contains(P::MANAGE_BOTS));
}

#[test]
fn community_role_permissions_are_ored() {
    let roles = [role(1, P::KICK_MEMBERS, 1), role(2, P::BAN_MEMBERS, 2)];
    let p = cp(subject(9, &roles), &ctx(P::VIEW_CHANNEL));
    assert!(p.contains(P::KICK_MEMBERS | P::BAN_MEMBERS | P::VIEW_CHANNEL));
}

#[test]
fn unknown_bits_never_grant() {
    let roles = [role(1, P::from_bits_retain(1 << 60 | 1 << 31), 1)];
    let ovs = [ov_role(0, P::from_bits_retain(1 << 61), P::empty())];
    let c = ctx(P::VIEW_CHANNEL);
    assert_eq!(cp(subject(2, &roles), &c), P::VIEW_CHANNEL);
    assert_eq!(chp(subject(2, &roles), &c, &text(&ovs)), P::VIEW_CHANNEL);
}

#[test]
fn role_allow_beats_role_deny_in_same_channel() {
    let roles = [role(1, P::empty(), 1), role(2, P::empty(), 2)];
    let ovs = [
        ov_role(2, P::empty(), P::SEND_MESSAGES),
        ov_role(1, P::SEND_MESSAGES, P::empty()),
    ];
    let p = chp(subject(3, &roles), &ctx(member_bits()), &text(&ovs));
    assert!(p.contains(P::SEND_MESSAGES));
}

#[test]
fn member_override_beats_role_override() {
    let roles = [role(1, P::empty(), 1)];
    let ovs = [
        ov_role(1, P::SEND_MESSAGES, P::empty()),
        ov_member(3, P::empty(), P::SEND_MESSAGES),
    ];
    let p = chp(subject(3, &roles), &ctx(member_bits()), &text(&ovs));
    assert!(!p.contains(P::SEND_MESSAGES));
    // Its dependants go with it.
    assert!(!p.intersects(P::ATTACH_FILES | P::EMBED_LINKS));
}

#[test]
fn role_override_beats_everyone_override() {
    let roles = [role(1, P::empty(), 1)];
    let ovs = [
        ov_role(0, P::empty(), P::SEND_MESSAGES),
        ov_role(1, P::SEND_MESSAGES, P::empty()),
    ];
    assert!(chp(subject(3, &roles), &ctx(member_bits()), &text(&ovs)).contains(P::SEND_MESSAGES));
}

#[test]
fn role_position_never_resolves_override_conflicts() {
    for (lo, hi) in [(1, 2), (2, 1)] {
        let roles = [role(1, P::empty(), lo), role(2, P::empty(), hi)];
        let ovs = [
            ov_role(1, P::empty(), P::ADD_REACTIONS),
            ov_role(2, P::ADD_REACTIONS, P::empty()),
        ];
        assert!(
            chp(subject(3, &roles), &ctx(member_bits()), &text(&ovs)).contains(P::ADD_REACTIONS)
        );
    }
}

#[test]
fn without_view_channel_only_community_bits_remain() {
    let roles = [role(1, P::KICK_MEMBERS | P::SEND_MESSAGES, 1)];
    let ovs = [ov_role(0, P::empty(), P::VIEW_CHANNEL)];
    let p = chp(subject(2, &roles), &ctx(member_bits()), &text(&ovs));
    assert_eq!(p, P::KICK_MEMBERS | P::CHANGE_NICKNAME);
}

#[test]
fn community_level_keeps_channel_scoped_bits_without_view_channel() {
    // VIEW_CHANNEL gating is per channel only (§3.1); community level keeps the bits.
    let bits = P::MANAGE_ROLES | P::MANAGE_CHANNELS | P::CREATE_INVITE | P::KICK_MEMBERS;
    let roles = [role(1, bits, 1)];
    assert_eq!(cp(subject(2, &roles), &ctx(P::empty())), bits);
    assert_eq!(
        chp(subject(2, &roles), &ctx(P::empty()), &text(&[])),
        P::KICK_MEMBERS
    );
    // The other dependencies still hold at community level.
    let send_deps = [role(1, P::ATTACH_FILES | P::SPEAK, 1)];
    assert_eq!(cp(subject(2, &send_deps), &ctx(P::empty())), P::empty());
}

#[test]
fn dependants_need_send_messages_and_connect() {
    let everyone = (member_bits() - P::SEND_MESSAGES) | P::SPEAK | P::MENTION_EVERYONE;
    let p = chp(
        subject(1, &[]),
        &ctx(everyone),
        &chan(ChannelKind::Voice, &[]),
    );
    assert!(!p.intersects(P::ATTACH_FILES | P::EMBED_LINKS | P::MENTION_EVERYONE | P::SPEAK));
    assert!(p.contains(P::VIEW_CHANNEL | P::ADD_REACTIONS));
}

#[test]
fn channel_kind_masks_inapplicable_bits() {
    let everyone = member_bits() | P::CONNECT | P::SPEAK;
    let c = ctx(everyone);
    assert!(!chp(subject(1, &[]), &c, &text(&[])).intersects(P::VOICE));
    assert!(
        chp(subject(1, &[]), &c, &chan(ChannelKind::Voice, &[])).contains(P::CONNECT | P::SPEAK)
    );
    let cat = chp(subject(1, &[]), &c, &chan(ChannelKind::Category, &[]));
    assert_eq!(cat & P::CHANNEL_SCOPED, everyone & P::CATEGORY_APPLICABLE);
    assert_eq!(applicable(ChannelKind::Stage), P::CHANNEL_SCOPED);
}

#[test]
fn synced_child_uses_parent_overrides() {
    let parent = [ov_role(0, P::empty(), P::SEND_MESSAGES)];
    let own = [ov_role(0, P::empty(), P::ADD_REACTIONS)];
    let mut ch = text(&own);
    ch.parent_overrides = Some(&parent);
    ch.sync_with_parent = true;
    let c = ctx(member_bits());
    let p = chp(subject(1, &[]), &c, &ch);
    assert!(!p.contains(P::SEND_MESSAGES) && p.contains(P::ADD_REACTIONS));
    ch.sync_with_parent = false;
    let p = chp(subject(1, &[]), &c, &ch);
    assert!(p.contains(P::SEND_MESSAGES) && !p.contains(P::ADD_REACTIONS));
}

#[test]
fn a_channel_without_parent_uses_its_own_overrides() {
    let own = [ov_role(0, P::empty(), P::ADD_REACTIONS)];
    let mut ch = text(&own);
    ch.sync_with_parent = true;
    assert!(!chp(subject(1, &[]), &ctx(member_bits()), &ch).contains(P::ADD_REACTIONS));
}

#[test]
fn malformed_override_never_allows_community_bits() {
    let ovs = [ov_member(1, P::KICK_MEMBERS | P::ADMINISTRATOR, P::empty())];
    let p = chp(subject(1, &[]), &ctx(member_bits()), &text(&ovs));
    assert!(!p.intersects(P::KICK_MEMBERS | P::ADMINISTRATOR));
}
