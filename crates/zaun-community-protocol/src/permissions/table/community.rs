//! Rows for session, community, member, role and governance commands.

use crate::bits::Permissions as P;

use crate::permissions::requirement::{Access, Requirement as R, Scope};

const fn co(p: P) -> R {
    R::bits(Scope::Community, p)
}

const MEMBER: R = R::access(Access::Member);
const BOUND: R = R::access(Access::Bound);

/// Specification §8.1, §8.3, §8.4, §8.9–8.11.
pub(super) const ROWS: &[(&str, R)] = &[
    ("session.hello", R::access(Access::Any)),
    ("community.create", R::access(Access::Unbound)),
    ("community.get", BOUND),
    ("community.icon.get", BOUND),
    ("community.rotations", R::access(Access::Any)),
    ("community.update", co(P::MANAGE_COMMUNITY)),
    ("community.picture.upload", co(P::MANAGE_COMMUNITY)),
    // The owner, or (recovery, §4.6) the member a rotated descriptor names as owner; the
    // handler decides which.
    ("community.descriptor.publish", MEMBER),
    ("community.leave", BOUND),
    ("member.list", MEMBER),
    ("member.get", MEMBER),
    ("member.get_many", MEMBER),
    // Computable from what members see; the channel must be one the actor views, the member
    // one `member.get` would show (§8.3).
    ("member.permissions", MEMBER),
    (
        "member.update",
        R {
            others: Some(P::MANAGE_NICKNAMES),
            ..co(P::CHANGE_NICKNAME)
        },
    ),
    // Avatars (§8.3): one's own goes with the nickname bit, so a timeout or a role without
    // it stops both; a moderator's reset is the nickname moderator's.
    ("member.avatar.upload", co(P::CHANGE_NICKNAME)),
    ("member.avatar.set", co(P::CHANGE_NICKNAME)),
    ("member.avatar.reset", co(P::MANAGE_NICKNAMES)),
    // Bios and banners (§8.3 "Profiles") go as avatars do.
    ("member.banner.upload", co(P::CHANGE_NICKNAME)),
    ("member.profile.set", co(P::CHANGE_NICKNAME)),
    ("member.profile.reset", co(P::MANAGE_NICKNAMES)),
    ("member.roles.update", co(P::MANAGE_ROLES)),
    ("member.kick", co(P::KICK_MEMBERS)),
    ("member.ban", co(P::BAN_MEMBERS)),
    ("member.unban", co(P::BAN_MEMBERS)),
    ("member.bans", co(P::BAN_MEMBERS)),
    ("member.timeout", co(P::TIMEOUT_MEMBERS)),
    ("role.create", co(P::MANAGE_ROLES)),
    ("role.update", co(P::MANAGE_ROLES)),
    ("role.delete", co(P::MANAGE_ROLES)),
    ("role.reorder", co(P::MANAGE_ROLES)),
    ("membership.request", R::access(Access::Unbound)),
    ("membership.approve", co(P::APPROVE_MEMBERS)),
    ("membership.reject", co(P::APPROVE_MEMBERS)),
    ("membership.suspend", co(P::KICK_MEMBERS)),
    ("membership.restore", co(P::KICK_MEMBERS)),
    ("membership.pending", co(P::APPROVE_MEMBERS)),
    // The full policy needs MANAGE_SAFETY; the public summary is open to any bound member.
    (
        "admission.policy.get",
        R {
            conditional: P::MANAGE_SAFETY,
            ..BOUND
        },
    ),
    ("admission.policy.update", co(P::MANAGE_SAFETY)),
    // The full record only for MANAGE_SAFETY.
    (
        "moderation.lockdown.get",
        R {
            conditional: P::MANAGE_SAFETY,
            ..MEMBER
        },
    ),
    ("moderation.lockdown.enable", co(P::MANAGE_SAFETY)),
    ("moderation.lockdown.disable", co(P::MANAGE_SAFETY)),
    ("report.create", MEMBER),
    ("report.list", co(P::MANAGE_REPORTS)),
    // The reporter may read their own report (specification §8.10).
    (
        "report.get",
        R {
            others: Some(P::MANAGE_REPORTS),
            ..MEMBER
        },
    ),
    ("report.review", co(P::MANAGE_REPORTS)),
    ("report.resolve", co(P::MANAGE_REPORTS)),
    (
        "verification.request",
        R {
            reserved: true,
            ..BOUND
        },
    ),
    (
        "verification.complete",
        R {
            reserved: true,
            ..BOUND
        },
    ),
    // Custom emoji and stickers (§8.16): managing them is a community bit; using them, and
    // fetching their images, is membership.
    ("expression.upload", co(P::MANAGE_EMOJIS)),
    ("expression.create", co(P::MANAGE_EMOJIS)),
    ("expression.update", co(P::MANAGE_EMOJIS)),
    ("expression.delete", co(P::MANAGE_EMOJIS)),
    ("expression.fetch", MEMBER),
    // AutoMod (§8.17): MANAGE_COMMUNITY.
    ("automod.rules.list", co(P::MANAGE_COMMUNITY)),
    ("automod.rules.create", co(P::MANAGE_COMMUNITY)),
    ("automod.rules.update", co(P::MANAGE_COMMUNITY)),
    ("automod.rules.delete", co(P::MANAGE_COMMUNITY)),
];
