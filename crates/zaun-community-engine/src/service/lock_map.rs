//! Wire restrictions ([`Restriction`]) to the resolver's [`LockdownRestrictions`] and back,
//! and the restrictions that affect one viewer (the public form, specification §8.10).

use zaun_community_protocol::command::object::Restriction as R;
use zaun_community_protocol::permissions::{EXPENSIVE_EXEMPT, LockdownRestrictions as L};

use crate::service::Actor;
use crate::service::moderation::mod_lockdowns::LockdownRow;

/// Every restriction in wire order, with its flag.
const PAIRS: [(R, L); 10] = [
    (R::PauseJoins, L::PAUSE_JOINS),
    (R::DisableInviteRedeem, L::DISABLE_INVITE_REDEEM),
    (R::DisableInviteCreate, L::DISABLE_INVITE_CREATE),
    (R::RequireApproval, L::REQUIRE_APPROVAL),
    (R::RestrictNewcomers, L::RESTRICT_NEWCOMERS),
    (R::DisableAttachments, L::DISABLE_ATTACHMENTS),
    (R::DisableLinks, L::DISABLE_LINKS),
    (R::DisableMassMentions, L::DISABLE_MASS_MENTIONS),
    (R::RestrictVoice, L::RESTRICT_VOICE),
    (R::RestrictExpensive, L::RESTRICT_EXPENSIVE),
];

/// Restrictions that bind every admitted non-owner member (permission bits and
/// `restrict_expensive`); `restrict_newcomers` binds only recent members.
const ON_MEMBERS: L = L::DISABLE_INVITE_CREATE
    .union(L::DISABLE_ATTACHMENTS)
    .union(L::DISABLE_LINKS)
    .union(L::DISABLE_MASS_MENTIONS)
    .union(L::RESTRICT_VOICE)
    .union(L::RESTRICT_EXPENSIVE);

/// The flags of wire restrictions.
#[must_use]
pub(super) fn flags(list: &[R]) -> L {
    PAIRS
        .iter()
        .filter(|(r, _)| list.contains(r))
        .fold(L::empty(), |acc, (_, f)| acc | *f)
}

/// The wire restrictions of `flags`, in canonical order.
#[must_use]
pub(super) fn wire(flags: L) -> Vec<R> {
    PAIRS
        .iter()
        .filter(|(_, f)| flags.contains(*f))
        .map(|(r, _)| *r)
        .collect()
}

/// The restrictions of `row` that apply to `viewer` at `now` (§8.10 public form).
// SPEC: "only the restrictions that apply to the viewer" is read as: none for the owner
// (exempt); for everyone else the permission-bit restrictions and `restrict_expensive`
// (unless the viewer holds `BAN_MEMBERS` or `MANAGE_SAFETY`), plus
// `restrict_newcomers` while the viewer is within the newcomer window. The admission controls
// (`pause_joins`, `disable_invite_redeem`, `require_approval`) bind joiners, not members.
#[must_use]
pub(super) fn affecting(row: &LockdownRow, viewer: &Actor, now: u64) -> Vec<R> {
    if viewer.is_owner {
        return Vec::new();
    }
    let mut on = row.flags & ON_MEMBERS;
    // S11: `restrict_expensive` spares `BAN_MEMBERS` and `MANAGE_SAFETY` holders.
    let cp = viewer.resolver(now).community().effective;
    if cp.intersects(EXPENSIVE_EXEMPT) {
        on -= L::RESTRICT_EXPENSIVE;
    }
    let admitted = viewer
        .member
        .joined_at
        .unwrap_or(viewer.member.requested_at);
    let window_ms = row.newcomer_window_s.saturating_mul(1000);
    if row.flags.contains(L::RESTRICT_NEWCOMERS) && now.saturating_sub(admitted) < window_ms {
        on |= L::RESTRICT_NEWCOMERS;
    }
    wire(on)
}
