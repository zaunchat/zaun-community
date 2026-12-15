//! Facts about a command the envelope layer and the engine need besides its body.

use super::{BodyError, Command, check};
use crate::ids::ChannelId;
use crate::limits::{SUSPENSION_MAX_MS, TIMEOUT_MAX_MS};

/// Channel-scoped commands: the channel comes from the envelope's `channel_id` (§7.1) or,
/// where §8 lists it, from the body.
const CHANNEL_SCOPED: &[&str] = &[
    "channel.update",
    "channel.delete",
    "channel.permissions.update",
    "message.send",
    "message.edit",
    "message.delete",
    "message.bulk_delete",
    "message.history",
    "message.pin",
    "message.unpin",
    "channel.pins",
    "reaction.add",
    "reaction.remove",
    "reaction.list",
    "reaction.clear",
    "message.get",
    "attachment.upload",
    "attachment.download",
    "voice.join",
    "signal.typing",
    "e2ee.group.create",
    "e2ee.group.get",
    "e2ee.roster.get",
    "e2ee.commit",
];

impl Command {
    /// Whether the command needs a channel: the envelope's `channel_id` or the body's
    /// ([`Command::channel_id`]). `invite.create` and `sync.events` name an optional or
    /// stream-dependent channel in the body only and are not listed.
    #[must_use]
    pub fn is_channel_scoped(&self) -> bool {
        CHANNEL_SCOPED.contains(&self.name())
    }

    /// The `channel_id` carried in the body, for commands whose §8/§10.5 body lists one.
    /// When both the envelope and the body carry one they must be equal (envelope layer).
    #[must_use]
    pub const fn channel_id(&self) -> Option<ChannelId> {
        match self {
            Self::ChannelUpdate(b) => b.channel_id,
            Self::ChannelDelete(b) => b.channel_id,
            Self::ChannelPermissionsUpdate(b) => b.channel_id,
            Self::ChannelPins(b) => b.channel_id,
            Self::SignalTyping(b) => b.channel_id,
            Self::VoiceJoin(b) => b.channel_id,
            Self::InviteCreate(b) => b.channel_id,
            Self::SyncEvents(b) => b.channel_id,
            Self::E2eeGroupCreate(b) => b.channel_id,
            Self::E2eeGroupGet(b) => b.channel_id,
            Self::E2eeRosterGet(b) => b.channel_id,
            Self::E2eeCommit(b) => b.channel_id,
            _ => None,
        }
    }

    /// Whether the command is mutating, hence idempotency-recorded (§7.3); the same rule as
    /// [`crate::envelope::is_mutating`] on the command's wire name.
    #[must_use]
    pub fn is_mutating(&self) -> bool {
        crate::envelope::is_mutating(self.name())
    }

    /// [`Command::validate`] plus the bounds relative to the host's clock: `member.timeout`
    /// `until` ≤ now + 28 days and `membership.suspend` `until` ≤ now + 90 days.
    ///
    /// SPEC: whether an `until` in the past is an error is not said; it is accepted here
    /// (the engine treats it as already elapsed).
    ///
    /// # Errors
    /// As [`Command::validate`], or `BAD_REQUEST{field: "until"}`.
    pub fn validate_at(&self, now_ms: u64) -> Result<(), BodyError> {
        self.validate()?;
        let (until, max) = match self {
            Self::MemberTimeout(b) => (b.until, TIMEOUT_MAX_MS),
            Self::MembershipSuspend(b) => (b.until, SUSPENSION_MAX_MS),
            _ => return Ok(()),
        };
        until.map_or(Ok(()), |u| {
            check::range("until", u, 0, now_ms.saturating_add(max))
        })
    }
}
