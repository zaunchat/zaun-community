//! The permission bitfield (permissions.md §1). Bit positions are frozen once released.
//!
//! The resolution algorithm lives in the `permissions` module; this module only names bits.

use bitflags::bitflags;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

bitflags! {
    /// A permission set. JSON: a canonical decimal string. SQLite: `i64` by bit-cast.
    ///
    /// Unknown bits are preserved by [`Permissions::from_bits_retain`] (permissions §1.2) and
    /// must be masked with [`Permissions::KNOWN`] before they grant anything.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Permissions: u64 {
        const VIEW_CHANNEL = 1 << 0;
        const MANAGE_CHANNELS = 1 << 1;
        const MANAGE_ROLES = 1 << 2;
        const MANAGE_COMMUNITY = 1 << 3;
        const VIEW_AUDIT_LOG = 1 << 4;
        const CREATE_INVITE = 1 << 5;
        const MANAGE_INVITES = 1 << 6;
        const KICK_MEMBERS = 1 << 7;
        const BAN_MEMBERS = 1 << 8;
        const TIMEOUT_MEMBERS = 1 << 9;
        const MANAGE_WEBHOOKS = 1 << 10;
        const MANAGE_EMOJIS = 1 << 11;
        const ADMINISTRATOR = 1 << 12;
        const CHANGE_NICKNAME = 1 << 13;
        const MANAGE_NICKNAMES = 1 << 14;
        const APPROVE_MEMBERS = 1 << 15;
        const SEND_MESSAGES = 1 << 16;
        const READ_MESSAGE_HISTORY = 1 << 17;
        const MANAGE_MESSAGES = 1 << 18;
        const ATTACH_FILES = 1 << 19;
        const EMBED_LINKS = 1 << 20;
        const ADD_REACTIONS = 1 << 21;
        const MENTION_EVERYONE = 1 << 22;
        const CREATE_THREADS = 1 << 23;
        const MANAGE_THREADS = 1 << 24;
        const SEND_MESSAGES_IN_THREADS = 1 << 25;
        const BYPASS_SLOWMODE = 1 << 26;
        const USE_APPLICATION_COMMANDS = 1 << 27;
        const KEEP_FILES = 1 << 28;
        const PIN_MESSAGES = 1 << 29;
        const MANAGE_BOTS = 1 << 30;
        const CONNECT = 1 << 32;
        const SPEAK = 1 << 33;
        const STREAM = 1 << 34;
        const VIDEO = 1 << 35;
        const MUTE_MEMBERS = 1 << 36;
        const DEAFEN_MEMBERS = 1 << 37;
        const MOVE_MEMBERS = 1 << 38;
        const MANAGE_REPORTS = 1 << 48;
        const MANAGE_SAFETY = 1 << 49;
    }
}

impl Permissions {
    /// Every bit assigned in protocol version 1. "All permissions" means this, never `u64::MAX`.
    pub const KNOWN: Self = Self::all();

    /// Voice and media bits (32–38), not applicable to text-like channels (permissions §1.3).
    pub const VOICE: Self = Self::CONNECT
        .union(Self::SPEAK)
        .union(Self::STREAM)
        .union(Self::VIDEO)
        .union(Self::MUTE_MEMBERS)
        .union(Self::DEAFEN_MEMBERS)
        .union(Self::MOVE_MEMBERS);

    /// Bits whose scope is "channel"; only these may appear in an override.
    pub const CHANNEL_SCOPED: Self = Self::VIEW_CHANNEL
        .union(Self::MANAGE_CHANNELS)
        .union(Self::MANAGE_ROLES)
        .union(Self::CREATE_INVITE)
        .union(Self::MANAGE_WEBHOOKS)
        .union(Self::SEND_MESSAGES)
        .union(Self::READ_MESSAGE_HISTORY)
        .union(Self::MANAGE_MESSAGES)
        .union(Self::ATTACH_FILES)
        .union(Self::EMBED_LINKS)
        .union(Self::ADD_REACTIONS)
        .union(Self::MENTION_EVERYONE)
        .union(Self::CREATE_THREADS)
        .union(Self::MANAGE_THREADS)
        .union(Self::SEND_MESSAGES_IN_THREADS)
        .union(Self::BYPASS_SLOWMODE)
        .union(Self::USE_APPLICATION_COMMANDS)
        .union(Self::KEEP_FILES)
        .union(Self::PIN_MESSAGES)
        .union(Self::VOICE);

    /// Bits only the owner and `ADMINISTRATOR` holders may grant or take away, in a role or an
    /// override (permissions §4.1, H5): they cost the host storage, not just the community.
    pub const ADMIN_GRANTED: Self = Self::KEEP_FILES;

    /// Bits only the owner may grant or take away, in a role (permissions §4.1, H6), and that
    /// `ADMINISTRATOR` does not imply (§3): who manages the community's bots is the owner's
    /// decision alone.
    pub const OWNER_GRANTED: Self = Self::MANAGE_BOTS;

    /// Every known bit that is not channel-scoped.
    pub const COMMUNITY_SCOPED: Self = Self::KNOWN.difference(Self::CHANNEL_SCOPED);

    /// The applicable channel bits of a `category` (permissions §1.3).
    pub const CATEGORY_APPLICABLE: Self = Self::VIEW_CHANNEL
        .union(Self::MANAGE_CHANNELS)
        .union(Self::MANAGE_ROLES)
        .union(Self::CREATE_INVITE);

    /// SQLite storage form (bit-cast, never compared numerically).
    #[must_use]
    pub const fn to_i64(self) -> i64 {
        i64::from_ne_bytes(self.bits().to_ne_bytes())
    }

    /// From the SQLite storage form, retaining unknown bits.
    #[must_use]
    pub const fn from_i64(value: i64) -> Self {
        Self::from_bits_retain(u64::from_ne_bytes(value.to_ne_bytes()))
    }
}

impl Serialize for Permissions {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        crate::json::u64_decimal::serialize(&self.bits(), s)
    }
}

impl<'de> Deserialize<'de> for Permissions {
    /// Retains unknown bits; commands that *set* bits must reject unknown ones themselves
    /// (permissions §1.2).
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        crate::json::u64_decimal::deserialize(d).map(Self::from_bits_retain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_positions() {
        assert_eq!(Permissions::APPROVE_MEMBERS.bits(), 1 << 15);
        assert_eq!(Permissions::BYPASS_SLOWMODE.bits(), 1 << 26);
        assert_eq!(Permissions::MANAGE_REPORTS.bits(), 1 << 48);
        assert_eq!(Permissions::MANAGE_SAFETY.bits(), 1 << 49);
        assert_eq!(Permissions::USE_APPLICATION_COMMANDS.bits(), 1 << 27);
        assert_eq!(Permissions::KEEP_FILES.bits(), 1 << 28);
        assert!(Permissions::CHANNEL_SCOPED.contains(Permissions::KEEP_FILES));
        assert_eq!(Permissions::PIN_MESSAGES.bits(), 1 << 29);
        assert!(Permissions::CHANNEL_SCOPED.contains(Permissions::PIN_MESSAGES));
        assert_eq!(Permissions::MANAGE_BOTS.bits(), 1 << 30);
        assert!(Permissions::COMMUNITY_SCOPED.contains(Permissions::MANAGE_BOTS));
        assert!(Permissions::OWNER_GRANTED.contains(Permissions::MANAGE_BOTS));
        assert_eq!(Permissions::KNOWN.bits().count_ones(), 40);
        assert!(
            Permissions::CHANNEL_SCOPED
                .intersection(Permissions::COMMUNITY_SCOPED)
                .is_empty()
        );
        assert!(Permissions::COMMUNITY_SCOPED.contains(Permissions::ADMINISTRATOR));
        assert!(Permissions::COMMUNITY_SCOPED.contains(Permissions::MANAGE_COMMUNITY));
    }

    #[test]
    fn unknown_bits_survive_json_and_sqlite() {
        let p = Permissions::from_bits_retain(1 << 63 | 1);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(json, "\"9223372036854775809\"");
        assert_eq!(serde_json::from_str::<Permissions>(&json).unwrap(), p);
        assert_eq!(Permissions::from_i64(p.to_i64()), p);
        assert_eq!(
            p.intersection(Permissions::KNOWN),
            Permissions::VIEW_CHANNEL
        );
    }
}
