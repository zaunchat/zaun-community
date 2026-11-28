//! The named restrictions of a lockdown and their permission bits.

use bitflags::bitflags;

use crate::bits::Permissions;

bitflags! {
    /// The restrictions a lockdown names (specification §8.10).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct LockdownRestrictions: u16 {
        /// `pause_joins`: checked by admission commands, not a permission bit.
        const PAUSE_JOINS = 1 << 0;
        /// `disable_invite_redeem`: checked by `invite.redeem`.
        const DISABLE_INVITE_REDEEM = 1 << 1;
        /// `disable_invite_create`: removes `CREATE_INVITE`.
        const DISABLE_INVITE_CREATE = 1 << 2;
        /// `require_approval`: checked by admission commands.
        const REQUIRE_APPROVAL = 1 << 3;
        /// `restrict_newcomers`: the newcomer mask for members admitted within the window.
        const RESTRICT_NEWCOMERS = 1 << 4;
        /// `disable_attachments`: removes `ATTACH_FILES`.
        const DISABLE_ATTACHMENTS = 1 << 5;
        /// `disable_links`: removes `EMBED_LINKS` (and the engine rejects content with links).
        const DISABLE_LINKS = 1 << 6;
        /// `disable_mass_mentions`: removes `MENTION_EVERYONE`.
        const DISABLE_MASS_MENTIONS = 1 << 7;
        /// `restrict_voice`: removes `CONNECT` and its dependants.
        const RESTRICT_VOICE = 1 << 8;
        /// `restrict_expensive`: checked by the expensive commands themselves
        /// (`message.history` depth, the channel streams of `sync.events` and `sync.resume`,
        /// `member.list` paging; see [`super::EXPENSIVE_HISTORY_DEPTH`] and
        /// [`super::EXPENSIVE_MEMBER_PAGE`]).
        const RESTRICT_EXPENSIVE = 1 << 9;
    }
}

/// The wire names of [`LockdownRestrictions`], in bit order.
const WIRE: [(&str, LockdownRestrictions); 10] = [
    ("pause_joins", LockdownRestrictions::PAUSE_JOINS),
    (
        "disable_invite_redeem",
        LockdownRestrictions::DISABLE_INVITE_REDEEM,
    ),
    (
        "disable_invite_create",
        LockdownRestrictions::DISABLE_INVITE_CREATE,
    ),
    ("require_approval", LockdownRestrictions::REQUIRE_APPROVAL),
    (
        "restrict_newcomers",
        LockdownRestrictions::RESTRICT_NEWCOMERS,
    ),
    (
        "disable_attachments",
        LockdownRestrictions::DISABLE_ATTACHMENTS,
    ),
    ("disable_links", LockdownRestrictions::DISABLE_LINKS),
    (
        "disable_mass_mentions",
        LockdownRestrictions::DISABLE_MASS_MENTIONS,
    ),
    ("restrict_voice", LockdownRestrictions::RESTRICT_VOICE),
    (
        "restrict_expensive",
        LockdownRestrictions::RESTRICT_EXPENSIVE,
    ),
];

impl LockdownRestrictions {
    /// Parses one wire name; `None` for an unknown restriction.
    #[must_use]
    pub fn from_wire(name: &str) -> Option<Self> {
        WIRE.iter().find(|(n, _)| *n == name).map(|(_, r)| *r)
    }

    /// The bits every member loses while these restrictions are active, before the
    /// per-member `restrict_newcomers` part (permissions §3.3).
    #[must_use]
    pub fn permission_mask(self) -> Permissions {
        let mut mask = Permissions::empty();
        let pairs = [
            (Self::DISABLE_INVITE_CREATE, Permissions::CREATE_INVITE),
            (Self::DISABLE_ATTACHMENTS, Permissions::ATTACH_FILES),
            // permissions.md §3.3; SPEC: specification §8.10 does not name the bit, but §8.5
            // rejects a URL without EMBED_LINKS with reason `lockdown`.
            (Self::DISABLE_LINKS, Permissions::EMBED_LINKS),
            (Self::DISABLE_MASS_MENTIONS, Permissions::MENTION_EVERYONE),
            (Self::RESTRICT_VOICE, Permissions::CONNECT),
        ];
        for (flag, bits) in pairs {
            if self.contains(flag) {
                mask |= bits;
            }
        }
        mask
    }
}
