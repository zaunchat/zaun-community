//! Event bodies (specification §9): the §9.2 catalogue, the stream of each event, and
//! decoding that ignores unknown event types (§9.4).
//!
//! The `envelope` module hands [`Event::parse`] the envelope's `type` and raw `body`.
//! Sequence, timestamp, actor and (for most events) `channel_id` are envelope fields (§7.4).

mod body;
mod dm_request;
mod e2ee;
mod macros;
mod parse;
mod voice;

pub use body::{
    ActivityEntry, AutomodAlert, AutomodRulesUpdated, BotRemoved, ChannelActivity, ChannelCreated,
    ChannelDeleted, ChannelsReordered, CommandsUpdated, DescriptorUpdated, DmClosed, EphemeralOp,
    ExpressionChanged, ExpressionDeleted, FailReason, InteractionAutocomplete, InteractionFailed,
    InteractionMessage, InteractionModal, InviteCreated, InviteUsed, MemberBanChanged, MemberLeft,
    MemberRemoved, MemberRolesUpdated, MemberTimedOut, MembershipUpdated, MessageCreated,
    MessageDeleted, MessageUpdated, MessagesBulkDeleted, PinsUpdated, PresenceSignal,
    PresenceSignals, ReactionChanged, RemovalReason, RoleDeleted, RolesReordered, SafetyAlert,
    SafetyAlertKind, TypingSignal, VisibilityReason,
};

use crate::command::BodyError;
use crate::command::object::{
    Attachment, BotCard, Channel, CommandPermissions, CommunityProfile, Empty, Interaction,
    LockdownView, Member, PolicyView, Report, Role, Stream,
};
pub use crate::limits::BULK_DELETE_MAX;
pub use dm_request::{DmRequestAccepted, DmRequestClosed, DmRequestEnd};
pub use e2ee::{E2eeCommitted, E2eeKeyPackagesLow, E2eeWelcome};
pub use parse::Parsed;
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
    // Pins (§8.5): the channel stream, like the message events.
    "channel.pins_updated" => PinsUpdated(PinsUpdated) [Channel];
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
    // Moderation (§8.3): holders of BAN_MEMBERS or VIEW_AUDIT_LOG.
    "member.banned" => MemberBanned(MemberBanChanged) [Member];
    "member.unbanned" => MemberUnbanned(MemberBanChanged) [Member];
    // Invitations (§8.6): holders of MANAGE_INVITES.
    "invite.created" => InviteCreated(InviteCreated) [Member];
    "invite.used" => InviteUsed(InviteUsed) [Member];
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
    // To members holding MANAGE_COMMUNITY (§8.14 "Command permissions").
    "command.permissions_updated" => CommandPermissionsUpdated(CommandPermissions) [Member];
    "interaction.created" => InteractionCreated(Box<Interaction>) [Live];
    "interaction.message" => InteractionMessage(InteractionMessage) [Live];
    "interaction.modal" => InteractionModal(InteractionModal) [Live];
    "interaction.autocomplete" => InteractionAutocomplete(InteractionAutocomplete) [Live];
    "interaction.failed" => InteractionFailed(InteractionFailed) [Live];
    // Direct messages (§8.15).
    "dm.created" => DmCreated(Box<Channel>) [Member];
    "dm.closed" => DmClosed(DmClosed) [Member];
    // Direct-message requests between members (§8.15.1): to the requester's and the
    // recipient's own streams.
    "dm.request.created" => DmRequestCreated(Box<crate::command::dm_request::DmRequest>) [Member];
    "dm.request.accepted" => DmRequestAccepted(Box<DmRequestAccepted>) [Member];
    "dm.request.closed" => DmRequestClosed(DmRequestClosed) [Member];
    // Flow control (§10.5): the host left out pushes (a stall, or a member gone inactive);
    // the client catches up with `sync.resume`.
    "sync.resume_hint" => SyncResumeHint(Empty) [Live];
    // Tiered push (§10.5): the heads of channels whose events a non-viewer was not sent.
    "channel.activity" => ChannelActivity(ChannelActivity) [Live];
    // Custom emoji and stickers (§8.16): every admitted member's stream.
    "expression.created" => ExpressionCreated(Box<ExpressionChanged>) [Member];
    "expression.updated" => ExpressionUpdated(Box<ExpressionChanged>) [Member];
    "expression.deleted" => ExpressionDeleted(ExpressionDeleted) [Member];
    // AutoMod (§8.17): rule changes to the owner and MANAGE_COMMUNITY holders; an alert on
    // the stream of the channel its rule names.
    "automod.rules_updated" => AutomodRulesUpdated(Box<AutomodRulesUpdated>) [Member];
    "automod.alert" => AutomodAlert(Box<AutomodAlert>) [Channel];
    // Rate limits (§12): a raid or a member cooling down, to the owner and MANAGE_SAFETY
    // holders.
    "safety.alert" => SafetyAlert(SafetyAlert) [Member];
    // Encrypted channels (ADR-0023): commits in order on the channel stream; a welcome and a
    // key-package top-up request to the member; changes due, live to the group's members.
    "e2ee.committed" => E2eeCommitted(E2eeCommitted) [Channel];
    "e2ee.welcome" => E2eeWelcome(E2eeWelcome) [Member];
    "e2ee.key_packages.low" => E2eeKeyPackagesLow(E2eeKeyPackagesLow) [Live];
    "e2ee.roster_due" => E2eeRosterDue(Box<crate::command::e2ee::Roster>) [Live];
}
