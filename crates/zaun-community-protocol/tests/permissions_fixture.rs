//! Shared builders for the `permissions_*` tests (`use crate::permissions_fixture`).
#![allow(dead_code, unreachable_pub)]

use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{MemberId, RoleId};
use zaun_community_protocol::model::{ChannelKind, MembershipState};
use zaun_community_protocol::permissions::{
    Channel, Context, Override, OverrideTarget, Party, Resolver, Role, Subject, Top,
};

/// Now: well after every admission time used in tests.
pub const NOW: u64 = 10_000_000_000;

pub fn mid(n: u8) -> MemberId {
    MemberId::from_bytes([n; 16])
}

pub fn rid(n: u8) -> RoleId {
    RoleId::from_bytes([n; 16])
}

pub fn role(n: u8, permissions: P, position: u32) -> Role {
    Role {
        id: rid(n),
        permissions,
        position,
    }
}

pub fn subject(n: u8, roles: &[Role]) -> Subject<'_> {
    Subject {
        id: mid(n),
        is_owner: false,
        state: MembershipState::Active,
        roles,
        timeout_until_ms: None,
        admitted_at_ms: 0,
    }
}

pub fn owner(n: u8) -> Subject<'static> {
    Subject {
        is_owner: true,
        ..subject(n, &[])
    }
}

pub fn ctx(everyone: P) -> Context<'static> {
    Context {
        now_ms: NOW,
        everyone,
        newcomer_restrictions: P::empty(),
        waiting_period_ms: 0,
        lockdown: None,
    }
}

pub fn chan(kind: ChannelKind, overrides: &[Override]) -> Channel<'_> {
    Channel {
        kind,
        overrides,
        parent_overrides: None,
        sync_with_parent: false,
        locked: false,
        participants: None,
    }
}

pub fn text(overrides: &[Override]) -> Channel<'_> {
    chan(ChannelKind::Text, overrides)
}

pub fn ov_role(n: u8, allow: P, deny: P) -> Override {
    let id = if n == 0 { RoleId::EVERYONE } else { rid(n) };
    Override {
        target: OverrideTarget::Role(id),
        allow,
        deny,
    }
}

pub fn ov_member(n: u8, allow: P, deny: P) -> Override {
    Override {
        target: OverrideTarget::Member(mid(n)),
        allow,
        deny,
    }
}

pub fn cp(s: Subject<'_>, c: &Context<'_>) -> P {
    Resolver::new(s, c).community().effective
}

pub fn chp(s: Subject<'_>, c: &Context<'_>, ch: &Channel<'_>) -> P {
    Resolver::new(s, c).channel(ch).effective
}

pub fn party(n: u8, top: u32) -> Party {
    Party {
        id: mid(n),
        is_owner: false,
        is_admin: false,
        top: Top::Position(top),
    }
}

pub fn owner_party(n: u8) -> Party {
    Party {
        id: mid(n),
        is_owner: true,
        is_admin: false,
        top: Top::Owner,
    }
}

/// The default member permissions used by most tests.
pub fn member_bits() -> P {
    P::VIEW_CHANNEL
        | P::SEND_MESSAGES
        | P::READ_MESSAGE_HISTORY
        | P::ADD_REACTIONS
        | P::ATTACH_FILES
        | P::EMBED_LINKS
        | P::CREATE_INVITE
        | P::CHANGE_NICKNAME
}
