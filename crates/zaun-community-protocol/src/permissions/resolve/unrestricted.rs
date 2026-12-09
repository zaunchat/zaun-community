//! Steps 1–6 of the resolution algorithm: grants only, no restriction (permissions §3).

use crate::bits::Permissions;
use crate::ids::{MemberId, RoleId};
use crate::model::ChannelKind;

use crate::permissions::input::{Channel, Override, OverrideTarget, Role};

/// `ALL` means every known bit, never `u64::MAX` (permissions §1.1).
pub const ALL: Permissions = Permissions::KNOWN;

/// Bits a timed-out member keeps (step 7a).
pub const TIMEOUT_KEEP: Permissions =
    Permissions::VIEW_CHANNEL.union(Permissions::READ_MESSAGE_HISTORY);

/// Bits the channel `locked` flag removes (step 7d).
pub const LOCK_MASK: Permissions = Permissions::SEND_MESSAGES
    .union(Permissions::SEND_MESSAGES_IN_THREADS)
    .union(Permissions::CREATE_THREADS)
    .union(Permissions::ADD_REACTIONS)
    .union(Permissions::ATTACH_FILES)
    .union(Permissions::EMBED_LINKS)
    .union(Permissions::MENTION_EVERYONE);

const SEND_DEPENDANTS: Permissions = Permissions::ATTACH_FILES
    .union(Permissions::EMBED_LINKS)
    .union(Permissions::MENTION_EVERYONE);

const CONNECT_DEPENDANTS: Permissions = Permissions::VOICE.difference(Permissions::CONNECT);

/// The channel bits that apply to a channel kind (§1.3).
#[must_use]
pub const fn applicable(kind: ChannelKind) -> Permissions {
    match kind {
        ChannelKind::Category => Permissions::CATEGORY_APPLICABLE,
        ChannelKind::Text | ChannelKind::Announcement | ChannelKind::Forum | ChannelKind::Dm => {
            Permissions::CHANNEL_SCOPED.difference(Permissions::VOICE)
        }
        ChannelKind::Voice | ChannelKind::Stage => Permissions::CHANNEL_SCOPED,
    }
}

/// Implicit dependencies (step 6) at channel level: no channel bit without `VIEW_CHANNEL`,
/// then [`community_dependencies`].
#[must_use]
pub const fn dependencies(mut p: Permissions) -> Permissions {
    if !p.contains(Permissions::VIEW_CHANNEL) {
        p = p.intersection(Permissions::COMMUNITY_SCOPED);
    }
    community_dependencies(p)
}

/// Implicit dependencies at community level: no attachment, embed or mass mention without
/// `SEND_MESSAGES`, no voice bit without `CONNECT`. There is no `VIEW_CHANNEL` gate here:
/// whether a member sees a channel is decided per channel (permissions §3.1).
#[must_use]
pub const fn community_dependencies(mut p: Permissions) -> Permissions {
    if !p.contains(Permissions::SEND_MESSAGES) {
        p = p.difference(SEND_DEPENDANTS);
    }
    if !p.contains(Permissions::CONNECT) {
        p = p.difference(CONNECT_DEPENDANTS);
    }
    p
}

/// Every bit that [`dependencies`] would also drop once `mask` is removed: used to attribute
/// a lost dependant to the restriction that removed its prerequisite.
#[must_use]
pub const fn with_dependants(mask: Permissions) -> Permissions {
    let mut out = mask;
    if mask.contains(Permissions::VIEW_CHANNEL) {
        out = out.union(Permissions::CHANNEL_SCOPED);
    }
    if out.contains(Permissions::SEND_MESSAGES) {
        out = out.union(SEND_DEPENDANTS);
    }
    if out.contains(Permissions::CONNECT) {
        out = out.union(CONNECT_DEPENDANTS);
    }
    out
}

/// `base(m)` for a non-owner (steps 1–2): `@everyone` OR the member's roles; with
/// `ADMINISTRATOR`, `ALL` except the owner-granted bits it does not hold itself
/// ([`Permissions::OWNER_GRANTED`], §3); otherwise masked by `KNOWN`.
#[must_use]
pub fn base(everyone: Permissions, roles: &[Role]) -> Permissions {
    let p = roles.iter().fold(everyone, |p, r| p | r.permissions);
    if p.contains(Permissions::ADMINISTRATOR) {
        admin_all(p)
    } else {
        p & Permissions::KNOWN
    }
}

/// What `ADMINISTRATOR` grants a member whose roles give `held`: every known bit, but an
/// owner-granted bit (`MANAGE_BOTS`) only when a role gives it explicitly (§3).
#[must_use]
pub const fn admin_all(held: Permissions) -> Permissions {
    ALL.difference(Permissions::OWNER_GRANTED)
        .union(held.intersection(Permissions::OWNER_GRANTED))
}

/// The grants of an owner or administrator in a channel.
#[must_use]
pub const fn all_in(kind: ChannelKind) -> Permissions {
    ALL.intersection(applicable(kind))
        .union(Permissions::COMMUNITY_SCOPED)
}

/// `grants(m, ch)` (steps 3–6) for a non-administrator whose base is `base`.
///
/// Overrides are aggregated per layer in one pass, so duplicate or reordered entries give
/// the same result (property 1).
#[must_use]
pub fn channel_grants(
    base: Permissions,
    member: MemberId,
    roles: &[Role],
    ch: &Channel<'_>,
) -> Permissions {
    let (mut every, mut role, mut own) = (Layer::default(), Layer::default(), Layer::default());
    for o in ch.effective_overrides() {
        match o.target {
            OverrideTarget::Role(id) if id == RoleId::EVERYONE => every.add(o),
            OverrideTarget::Role(id) if roles.iter().any(|r| r.id == id) => role.add(o),
            OverrideTarget::Member(id) if id == member => own.add(o),
            _ => {}
        }
    }
    let p = own.apply(role.apply(every.apply(base))) & Permissions::KNOWN;
    if !p.contains(Permissions::VIEW_CHANNEL) {
        return p & Permissions::COMMUNITY_SCOPED;
    }
    dependencies(p) & (applicable(ch.kind) | Permissions::COMMUNITY_SCOPED)
}

/// One override layer: its denies apply first, then its allows (§3.2 rule 4).
#[derive(Default)]
struct Layer {
    allow: Permissions,
    deny: Permissions,
}

impl Layer {
    fn add(&mut self, o: &Override) {
        // SPEC: overrides may hold only channel-scoped bits (§2.2). If a malformed one holds
        // other known bits, least privilege honours its deny but never its allow.
        self.allow |= o.allow & Permissions::CHANNEL_SCOPED;
        self.deny |= o.deny;
    }

    fn apply(&self, p: Permissions) -> Permissions {
        (p - self.deny) | self.allow
    }
}
