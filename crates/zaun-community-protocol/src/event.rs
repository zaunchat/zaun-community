//! Event bodies (specification §9): the §9.2 catalogue, the stream of each event, and
//! decoding that ignores unknown event types (§9.4).
//!
//! The `envelope` module hands [`Event::parse`] the envelope's `type` and raw `body`.
//! Sequence, timestamp, actor and (for most events) `channel_id` are envelope fields (§7.4).

mod body;
mod macros;
mod voice;

pub use body::{
    ActivityEntry, BotRemoved, ChannelActivity, ChannelCreated, ChannelDeleted, ChannelsReordered,
    CommandsUpdated, DescriptorUpdated, DmClosed, EphemeralOp, FailReason, InteractionAutocomplete,
    InteractionFailed, InteractionMessage, InteractionModal, MemberLeft, MemberRemoved,
    MemberRolesUpdated, MemberTimedOut, MembershipUpdated, MessageCreated, MessageDeleted,
    MessageUpdated, MessagesBulkDeleted, PresenceSignal, PresenceSignals, ReactionChanged,
    RemovalReason, RoleDeleted, RolesReordered, TypingSignal, VisibilityReason,
};

use crate::command::BodyError;
use crate::command::object::{
    Attachment, BotCard, Channel, CommunityProfile, Empty, Interaction, LockdownView, Member,
    PolicyView, Report, Role, Stream,
};
pub use crate::limits::BULK_DELETE_MAX;
pub use voice::{
    VoiceJoined, VoiceKeys, VoiceKeysRequest, VoiceLeft, VoiceLeftReason, VoiceSignal, VoiceUpdated,
};

macros::events! {
    "message.created" => MessageCreated(MessageCreated) [Channel];
    "message.updated" => MessageUpdated(MessageUpdated) [Channel];
    "message.deleted" => MessageDeleted(MessageDeleted) [Channel];
    "messages.bulk_deleted" => MessagesBulkDeleted(MessagesBulkDeleted) [Channel];
    "reaction.added" => ReactionAdded(ReactionChanged) [Channel];
    "reaction.removed" => ReactionRemoved(ReactionChanged) [Channel];
    "community.updated" => CommunityUpdated(CommunityProfile) [Member];
    "community.descriptor_updated" => DescriptorUpdated(DescriptorUpdated) [Member];
    "channel.created" => ChannelCreated(Box<ChannelCreated>) [Member];
    "channel.updated" => ChannelUpdated(Box<Channel>) [Member];
    "channel.deleted" => ChannelDeleted(ChannelDeleted) [Member];
    "channel.reordered" => ChannelReordered(ChannelsReordered) [Member];
    "role.created" => RoleCreated(Role) [Member];
    "role.updated" => RoleUpdated(Role) [Member];
    "role.deleted" => RoleDeleted(RoleDeleted) [Member];
    "role.reordered" => RoleReordered(RolesReordered) [Member];
    // SPEC: member stream to the subject, live to others (§9.2).
    "member.roles_updated" => MemberRolesUpdated(MemberRolesUpdated) [Member, Live];
    "member.timed_out" => MemberTimedOut(MemberTimedOut) [Member];
    "member.joined" => MemberJoined(Member) [Live];
    "member.left" => MemberLeft(MemberLeft) [Live];
    "member.updated" => MemberUpdated(Member) [Live];
    "member.removed" => MemberRemoved(MemberRemoved) [Live];
    "membership.requested" => MembershipRequested(Member) [Member];
    "membership.updated" => MembershipUpdated(MembershipUpdated) [Member];
    "admission.policy.updated" => AdmissionPolicyUpdated(PolicyView) [Member];
    "moderation.lockdown.updated" => LockdownUpdated(LockdownView) [Member];
    // The uploader's own stream: the host stored the file (or gave up on it).
    "attachment.updated" => AttachmentUpdated(Attachment) [Member];
    "report.created" => ReportCreated(Box<Report>) [Member];
    "report.updated" => ReportUpdated(Box<Report>) [Member];
    // Voice (§8.12): live only; participants exist while connected.
    "voice.joined" => VoiceJoined(VoiceJoined) [Live];
    "voice.left" => VoiceLeft(VoiceLeft) [Live];
    "voice.updated" => VoiceUpdated(VoiceUpdated) [Live];
    "voice.signal" => VoiceSignal(VoiceSignal) [Live];
    "voice.keys" => VoiceKeys(VoiceKeys) [Live];
    "voice.keys.request" => VoiceKeysRequest(VoiceKeysRequest) [Live];
    "signal.typing" => SignalTyping(TypingSignal) [Live];
    "signal.presence" => SignalPresence(PresenceSignals) [Live];
    // Bots (§8.13, §8.14).
    "bot.updated" => BotUpdated(Box<BotCard>) [Member];
    "bot.removed" => BotRemoved(BotRemoved) [Member];
    "command.updated" => CommandUpdated(CommandsUpdated) [Member];
    "interaction.created" => InteractionCreated(Box<Interaction>) [Live];
    "interaction.message" => InteractionMessage(InteractionMessage) [Live];
    "interaction.modal" => InteractionModal(InteractionModal) [Live];
    "interaction.autocomplete" => InteractionAutocomplete(InteractionAutocomplete) [Live];
    "interaction.failed" => InteractionFailed(InteractionFailed) [Live];
    // Direct messages (§8.15).
    "dm.created" => DmCreated(Box<Channel>) [Member];
    "dm.closed" => DmClosed(DmClosed) [Member];
    // Flow control (§10.5): the host left out pushes (a stall, or a member gone inactive);
    // the client catches up with `sync.resume`.
    "sync.resume_hint" => SyncResumeHint(Empty) [Live];
    // Tiered push (§10.5): the heads of channels whose events a non-viewer was not sent.
    "channel.activity" => ChannelActivity(ChannelActivity) [Live];
}

/// The result of decoding an event: known, or an unknown `type` that the client ignores
/// while still advancing the stream's cursor by its `sequence` (§9.4). Events in reserved
/// namespaces (§13) are unknown too.
// `Unknown` is rare and carries nothing; boxing every known event would cost more.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    /// A catalogue event.
    Known(Event),
    /// Not in the v1 catalogue: ignore.
    Unknown,
}

impl Event {
    /// Decodes an event body. Unknown types are [`Parsed::Unknown`], never an error.
    ///
    /// # Errors
    /// A known event whose body is malformed, or a `messages.bulk_deleted` above 1 000 ids.
    pub fn parse(type_: &str, body: &str) -> Result<Parsed, BodyError> {
        let Some(event) = Self::decode(type_, body)? else {
            return Ok(Parsed::Unknown);
        };
        if let Self::MessagesBulkDeleted(b) = &event {
            crate::command::check::count("message_ids", b.message_ids.len(), BULK_DELETE_MAX)?;
        }
        Ok(Parsed::Known(event))
    }

    /// The primary stream (§9.2): the first of [`Event::streams`].
    #[must_use]
    pub const fn stream(&self) -> Stream {
        match self.streams() {
            [first, ..] => *first,
            [] => Stream::Live,
        }
    }
}
