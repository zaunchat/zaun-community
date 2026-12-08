//! Command bodies and their responses (specification §6.2, §8, §10).
//!
//! The `envelope` module hands [`Command::parse`] the envelope's `type` and raw `body` JSON.
//! Bodies never carry authorship, timestamps, sequence numbers or ids for new objects (§7.1);
//! unknown fields are ignored. Optional fields (`x?`) may be absent or `null`; fields written
//! without `?` are required, and `x: T | null` without `?` is required but nullable. In update
//! commands an absent field keeps the value and `null` clears it ([`crate::json::Patch`]);
//! `null` on a non-nullable field is `BAD_REQUEST`.
//!
//! [`Command::parse`] decodes **and** runs the state-free checks ([`Validate`]); checks that
//! need community state (permissions, hierarchy, existence) are the engine's.

mod body;
pub(crate) mod check;
mod error;
mod macros;
mod parse;
mod reserved;
mod scope;

pub mod app;
pub mod attachment;
pub mod audit;
pub mod automod;
pub mod bot;
pub mod channel;
pub mod community;
pub mod dm;
pub mod expression;
pub mod interaction;
pub mod invite;
pub mod lockdown;
pub mod member;
pub mod membership;
pub mod message;
pub mod migration;
pub mod object;
pub mod presence;
pub mod report;
pub mod role;
pub mod session;
pub mod signal;
pub mod sync;
pub mod voice;

pub use body::{Body, BodyVisitor, Validate};
pub use error::BodyError;
pub use reserved::{RESERVED_COMMANDS, RESERVED_NAMESPACES, TypeClass, classify, max_envelope};

use object::{AutomodRule, BotCard, Channel, Empty, Expression, Lockdown, Member, Report, Role};

macros::commands! {
    "session.hello" => SessionHello(session::Hello) -> session::Welcome;
    "community.create" => CommunityCreate(community::Create) -> community::Created;
    "community.get" => CommunityGet(community::Get) -> community::Info;
    "community.icon.get" => CommunityIconGet(community::IconGet) -> community::Icon;
    "community.rotations" => CommunityRotations(community::Rotations) -> community::RotationPage;
    "community.update" => CommunityUpdate(community::Update) -> community::ProfileResponse;
    "community.descriptor.publish" => CommunityDescriptorPublish(community::DescriptorPublish) -> community::Published;
    "community.leave" => CommunityLeave(community::Leave) -> Empty;
    "channel.create" => ChannelCreate(channel::Create) -> Channel;
    "channel.update" => ChannelUpdate(channel::Update) -> Channel;
    "channel.delete" => ChannelDelete(channel::Delete) -> Empty;
    "channel.reorder" => ChannelReorder(channel::Reorder) -> Empty;
    "channel.permissions.update" => ChannelPermissionsUpdate(channel::PermissionsUpdate) -> Channel;
    "member.list" => MemberList(member::List) -> member::Page;
    "member.get" => MemberGet(member::Get) -> Member;
    "member.update" => MemberUpdate(member::Update) -> Member;
    "member.roles.update" => MemberRolesUpdate(member::RolesUpdate) -> Member;
    "member.kick" => MemberKick(member::Kick) -> Empty;
    "member.ban" => MemberBan(member::BanMember) -> member::Banned;
    "member.unban" => MemberUnban(member::Unban) -> Empty;
    "member.bans" => MemberBans(member::Bans) -> member::BanPage;
    "member.timeout" => MemberTimeout(member::Timeout) -> Member;
    "member.status.set" => MemberStatusSet(presence::StatusSet) -> Member;
    "member.avatar.upload" => MemberAvatarUpload(member::AvatarUpload) -> expression::Uploaded;
    "member.avatar.set" => MemberAvatarSet(member::AvatarSet) -> Member;
    "member.avatar.reset" => MemberAvatarReset(member::AvatarReset) -> Member;
    "role.create" => RoleCreate(role::Create) -> Role;
    "role.update" => RoleUpdate(role::Update) -> Role;
    "role.delete" => RoleDelete(role::Delete) -> Empty;
    "role.reorder" => RoleReorder(role::Reorder) -> Empty;
    "message.send" => MessageSend(message::Send) -> message::Sent;
    "message.edit" => MessageEdit(message::Edit) -> message::Sequenced;
    "message.delete" => MessageDelete(message::Delete) -> message::Sequenced;
    "message.bulk_delete" => MessageBulkDelete(message::BulkDelete) -> message::BulkDeleted;
    "message.history" => MessageHistory(message::History) -> message::HistoryPage;
    "message.search" => MessageSearch(message::Search) -> message::SearchPage;
    "message.pin" => MessagePin(message::Pin) -> Empty;
    "message.unpin" => MessageUnpin(message::Unpin) -> Empty;
    "channel.pins" => ChannelPins(message::Pins) -> message::PinsPage;
    "reaction.add" => ReactionAdd(message::ReactionAdd) -> Empty;
    "reaction.remove" => ReactionRemove(message::ReactionRemove) -> Empty;
    "attachment.upload" => AttachmentUpload(attachment::Upload) -> attachment::Uploading;
    "attachment.download" => AttachmentDownload(attachment::Download) -> object::Attachment;
    "attachment.keep" => AttachmentKeep(attachment::Keep) -> object::Attachment;
    "invite.create" => InviteCreate(invite::Create) -> invite::Created;
    "invite.redeem" => InviteRedeem(invite::Redeem) -> invite::Admitted;
    "invite.revoke" => InviteRevoke(invite::Revoke) -> Empty;
    "invite.list" => InviteList(invite::List) -> invite::Page;
    "invite.uses" => InviteUses(invite::Uses) -> invite::UsePage;
    "audit.list" => AuditList(audit::List) -> audit::Page;
    "sync.snapshot" => SyncSnapshot(sync::Snapshot) -> sync::SnapshotPage;
    "sync.events" => SyncEvents(sync::Events) -> sync::EventsPage;
    "sync.resume" => SyncResume(sync::Resume) -> sync::Resumed;
    "sync.ack" => SyncAck(sync::Ack) -> Empty;
    "membership.request" => MembershipRequest(membership::Request) -> invite::Admitted;
    "membership.approve" => MembershipApprove(membership::Approve) -> Member;
    "membership.reject" => MembershipReject(membership::Reject) -> Empty;
    "membership.suspend" => MembershipSuspend(membership::Suspend) -> Member;
    "membership.restore" => MembershipRestore(membership::Restore) -> Member;
    "membership.pending" => MembershipPending(membership::Pending) -> membership::PendingPage;
    "admission.policy.get" => AdmissionPolicyGet(membership::PolicyGet) -> membership::PolicyResponse;
    "admission.policy.update" => AdmissionPolicyUpdate(membership::PolicyUpdate) -> membership::PolicyUpdated;
    "moderation.lockdown.get" => LockdownGet(lockdown::Get) -> lockdown::GetResponse;
    "moderation.lockdown.enable" => LockdownEnable(lockdown::Enable) -> Lockdown;
    "moderation.lockdown.disable" => LockdownDisable(lockdown::Disable) -> Empty;
    "report.create" => ReportCreate(report::Create) -> report::Created;
    "report.list" => ReportList(report::List) -> report::Page;
    "report.get" => ReportGet(report::Get) -> Report;
    "report.review" => ReportReview(report::Review) -> Report;
    "report.resolve" => ReportResolve(report::Resolve) -> Report;
    "voice.join" => VoiceJoin(voice::Join) -> voice::Joined;
    "voice.leave" => VoiceLeave(voice::Leave) -> Empty;
    "voice.update" => VoiceUpdate(voice::Update) -> Empty;
    "voice.signal" => VoiceSignal(voice::Signal) -> Empty;
    "voice.keys" => VoiceKeys(voice::Keys) -> Empty;
    "voice.keys.request" => VoiceKeysRequest(voice::KeysRequest) -> Empty;
    "voice.moderate" => VoiceModerate(voice::Moderate) -> Empty;
    "signal.typing" => SignalTyping(signal::Typing) -> signal::NoResponse;
    "signal.presence" => SignalPresence(signal::Presence) -> signal::NoResponse;
    "presence.list" => PresenceList(presence::List) -> presence::Presences;
    "migration.reauth" => MigrationReauth(migration::Reauth) -> invite::Admitted;
    "bot.install" => BotInstall(bot::Install) -> BotCard;
    "bot.update" => BotUpdate(bot::Update) -> BotCard;
    "bot.grant" => BotGrant(bot::Grant) -> BotCard;
    "bot.enable" => BotEnable(bot::Enable) -> BotCard;
    "bot.disable" => BotDisable(bot::Disable) -> BotCard;
    "bot.remove" => BotRemove(bot::Remove) -> Empty;
    "bot.register" => BotRegister(bot::Register) -> BotCard;
    "bot.configure" => BotConfigure(bot::Configure) -> bot::Configured;
    "bot.list" => BotList(bot::List) -> bot::Bots;
    "bot.get" => BotGet(bot::Target) -> BotCard;
    "bot.logs" => BotLogs(bot::Logs) -> bot::LogPage;
    "command.set" => CommandSet(app::Set) -> app::Commands;
    "command.list" => CommandList(app::List) -> app::Commands;
    "command.permissions.get" => CommandPermissionsGet(app::PermissionsGet) -> app::PermissionsList;
    "command.permissions.update" => CommandPermissionsUpdate(app::PermissionsUpdate) -> object::CommandPermissions;
    "interaction.create" => InteractionCreate(interaction::Create) -> interaction::Created;
    "interaction.respond" => InteractionRespond(interaction::Respond) -> interaction::Replied;
    "interaction.followup" => InteractionFollowup(interaction::Followup) -> interaction::Replied;
    "interaction.original.edit" => InteractionOriginalEdit(interaction::OriginalEdit) -> Empty;
    "interaction.original.delete" => InteractionOriginalDelete(interaction::OriginalDelete) -> Empty;
    "dm.open" => DmOpen(dm::Open) -> Channel;
    "dm.close" => DmClose(dm::Close) -> Empty;
    "dm.list" => DmList(dm::List) -> dm::Channels;
    "member.settings.get" => MemberSettingsGet(dm::SettingsGet) -> dm::Settings;
    "member.settings.update" => MemberSettingsUpdate(dm::SettingsUpdate) -> dm::Settings;
    "expression.upload" => ExpressionUpload(expression::Upload) -> expression::Uploaded;
    "expression.create" => ExpressionCreate(expression::Create) -> Expression;
    "expression.update" => ExpressionUpdate(expression::Update) -> Expression;
    "expression.delete" => ExpressionDelete(expression::Delete) -> Empty;
    "expression.fetch" => ExpressionFetch(expression::Fetch) -> expression::Fetched;
    "automod.rules.list" => AutomodRulesList(automod::List) -> automod::Rules;
    "automod.rules.create" => AutomodRulesCreate(automod::Create) -> AutomodRule;
    "automod.rules.update" => AutomodRulesUpdate(automod::Update) -> AutomodRule;
    "automod.rules.delete" => AutomodRulesDelete(automod::Delete) -> Empty;
}
