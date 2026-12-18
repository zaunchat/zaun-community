//! Command handlers (specification §8, §10), one folder per resource and one file per
//! command, behind one [`dispatch`] match. See `HANDLERS.md` for how to add one.
//!
//! A handler runs inside the command's single SQLite transaction with a [`Ctx`]. It returns
//! the response body as JSON, or a [`ServiceError`]: [`ServiceError::Reply`] carries the
//! error to answer (the transaction rolls back), [`ServiceError::Internal`] becomes
//! `INTERNAL` with no detail on the wire.

pub(crate) mod attachments;
pub(crate) mod audit;
pub(crate) mod automod;
pub(crate) mod bots;
pub(crate) mod channels;
pub(crate) mod common;
pub(crate) mod community;
pub(crate) mod dm_requests;
pub(crate) mod dms;
pub(crate) mod e2ee;
pub(crate) mod expressions;
pub(crate) mod interactions;
pub(crate) mod invites;
pub(crate) mod lockdown;
pub(crate) mod members;
pub(crate) mod membership;
pub(crate) mod messages;
pub(crate) mod migration;
pub(crate) mod presence;
pub(crate) mod ratelimit;
pub(crate) mod reactions;
pub(crate) mod reports;
pub(crate) mod review;
pub(crate) mod roles;
pub(crate) mod session;
pub(crate) mod signals;
pub(crate) mod sync;
pub(crate) mod voice;

pub use presence::state as presence_state;
pub use review::state::HeldReviews;

pub use attachments::notify::{UploadOutcome, announce_kept, notify_keeper, notify_uploader};
pub use channels::view::{ChannelView, floor_of, floor_or_head};
pub use common::actor::Actor;
pub use common::audience::{
    Audience, resolve as resolve_audience, resolve_among as resolve_audience_among,
};
pub use common::community_scope::CommunityScope;
pub use common::ctx::Ctx;
pub use common::error::{ServiceError, body_error, denial, refusal};
pub use common::event_json::{envelope as event_envelope, render as render_event};
pub use common::handled::{Handled, not_yet, ok};
pub use common::types::{
    EnvelopeInfo, HelloProof, HostInfo, LiveEvent, SessionChanges, SessionInfo,
};
pub(crate) use community::adopt::adopt;
pub use community::leave::{END_GRACE_MS, REMOVED_KEEP_MS};
pub use community::{AdoptError, Adopted};
pub(crate) use interactions::timers::interaction_timers;
pub(crate) use invites::link::{redact_response, restore_response};
pub(crate) use lockdown::expire::moderation_tick;
pub use migration::reauth::REAUTH_STALE_MS;
pub(crate) use presence::timers::status_timers;
pub use voice::probe::probe as voice_probe;
pub use voice::reconcile::reconcile as voice_reconcile;
pub use voice::roster::roster as voice_roster;

use zaun_community_protocol::command::Command;

/// Runs the handler of `command`.
///
/// # Errors
/// The handler's error.
pub fn dispatch(command: &Command, ctx: &mut Ctx<'_>) -> Handled {
    use Command as C;
    common::scope::channel_agreement(ctx, command)?;
    match command {
        // session
        C::SessionHello(b) => session::hello::hello(ctx, b),
        // community
        C::CommunityCreate(b) => community::create::create(ctx, b),
        C::CommunityGet(_) => community::get::get(ctx),
        C::CommunityLeave(_) => community::leave::leave(ctx),
        C::CommunityIconGet(_)
        | C::CommunityRotations(_)
        | C::CommunityUpdate(_)
        | C::CommunityPictureUpload(_)
        | C::CommunityDescriptorPublish(_) => community::route(ctx, command),
        // channel
        C::ChannelCreate(b) => channels::create::create(ctx, b),
        C::ChannelUpdate(_)
        | C::ChannelDelete(_)
        | C::ChannelReorder(_)
        | C::ChannelPermissionsUpdate(_) => channels::route(ctx, command),
        // member
        C::MemberList(_)
        | C::MemberGet(_)
        | C::MemberGetMany(_)
        | C::MemberPermissions(_)
        | C::MemberUpdate(_)
        | C::MemberRolesUpdate(_)
        | C::MemberKick(_)
        | C::MemberBan(_)
        | C::MemberUnban(_)
        | C::MemberBans(_)
        | C::MemberTimeout(_)
        | C::MemberAvatarUpload(_)
        | C::MemberAvatarSet(_)
        | C::MemberAvatarReset(_)
        | C::MemberBannerUpload(_)
        | C::MemberProfileSet(_)
        | C::MemberProfileReset(_) => members::route(ctx, command),
        // role
        C::RoleCreate(_) | C::RoleUpdate(_) | C::RoleDelete(_) | C::RoleReorder(_) => {
            roles::route(ctx, command)
        }
        // message
        C::MessageSend(b) => messages::send::send(ctx, b),
        C::MessageEdit(b) => messages::edit::edit(ctx, b),
        C::MessageDelete(b) => messages::delete::delete(ctx, b),
        C::MessageBulkDelete(b) => messages::bulk_delete::bulk_delete(ctx, b),
        C::MessageHistory(b) => messages::history::history(ctx, b),
        C::MessageGet(b) => messages::history::get(ctx, b),
        C::MessageSearch(b) => messages::search::search(ctx, b),
        C::MessagePin(b) => messages::pins::pin(ctx, b),
        C::MessageUnpin(b) => messages::pins::unpin(ctx, b),
        C::ChannelPins(b) => messages::pins::list(ctx, b),
        C::ReactionAdd(_) | C::ReactionRemove(_) | C::ReactionList(_) | C::ReactionClear(_) => {
            reactions::route(ctx, command)
        }
        C::AttachmentUpload(b) => attachments::upload::upload(ctx, b),
        C::AttachmentDownload(b) => attachments::download::download(ctx, b),
        C::AttachmentKeep(b) => attachments::keep::keep(ctx, b),
        // invite
        C::InviteCreate(b) => invites::create::create(ctx, b),
        C::InviteRedeem(b) => invites::redeem::redeem(ctx, b),
        C::InviteRevoke(b) => invites::revoke::revoke(ctx, b),
        C::InviteList(b) => invites::list::list(ctx, b),
        C::InviteUses(b) => invites::uses::uses(ctx, b),
        // audit
        C::AuditList(b) => audit::list::list(ctx, b),
        // sync
        C::SyncSnapshot(b) => sync::snapshot::snapshot(ctx, b),
        C::SyncEvents(b) => sync::events::events(ctx, b),
        C::SyncResume(b) => sync::resume::resume(ctx, b),
        C::SyncAck(b) => sync::ack::ack(ctx, b),
        // membership and admission
        C::MembershipRequest(_)
        | C::MembershipApprove(_)
        | C::MembershipReject(_)
        | C::MembershipSuspend(_)
        | C::MembershipRestore(_)
        | C::MembershipPending(_)
        | C::AdmissionPolicyGet(_)
        | C::AdmissionPolicyUpdate(_) => membership::route(ctx, command),
        // moderation: lockdown and reports
        C::LockdownGet(_) | C::LockdownEnable(_) | C::LockdownDisable(_) => {
            lockdown::route(ctx, command)
        }
        C::ReportCreate(_)
        | C::ReportList(_)
        | C::ReportGet(_)
        | C::ReportReview(_)
        | C::ReportResolve(_) => reports::route(ctx, command),
        // voice
        C::VoiceJoin(b) => voice::join::join(ctx, b),
        C::VoiceLeave(_) => voice::leave::leave(ctx),
        C::VoiceUpdate(b) => voice::update::update(ctx, b),
        C::VoiceSignal(b) => voice::signal::signal(ctx, b),
        C::VoiceKeys(b) => voice::keys::keys(ctx, b),
        C::VoiceKeysRequest(b) => voice::keys_request::request(ctx, b),
        C::E2eeKeyPackagesPublish(b) => e2ee::publish::publish(ctx, b),
        C::E2eeGroupCreate(b) => e2ee::group::create(ctx, b),
        C::E2eeGroupGet(b) => e2ee::group::get(ctx, b),
        C::E2eeRosterGet(b) => e2ee::roster::get(ctx, b),
        C::E2eeCommit(b) => e2ee::commit::commit(ctx, b),
        C::VoiceModerate(b) => voice::moderate::moderate(ctx, b),
        // signals never get a response (§10.5); the pipeline drops them before dispatch.
        C::SignalTyping(_) | C::SignalPresence(_) => signals::route(ctx, command),
        // presence (§10.5) and custom status (§8.3)
        C::MemberStatusSet(b) => presence::set::set(ctx, b),
        C::PresenceList(b) => presence::list::list(ctx, b),
        // host migration
        C::MigrationReauth(b) => migration::reauth::reauth(ctx, b),
        // bots (§8.13): BOTS-X
        C::BotInstall(_)
        | C::BotUpdate(_)
        | C::BotGrant(_)
        | C::BotEnable(_)
        | C::BotDisable(_)
        | C::BotRemove(_)
        | C::BotRegister(_)
        | C::BotConfigure(_)
        | C::BotList(_)
        | C::BotGet(_)
        | C::BotLogs(_) => bots::route(ctx, command),
        // application commands and interactions (§8.14): BOTS-Y
        C::CommandSet(_)
        | C::CommandList(_)
        | C::CommandPermissionsGet(_)
        | C::CommandPermissionsUpdate(_)
        | C::InteractionCreate(_)
        | C::InteractionRespond(_)
        | C::InteractionFollowup(_)
        | C::InteractionOriginalEdit(_)
        | C::InteractionOriginalDelete(_) => interactions::route(ctx, command),
        // direct messages (§8.15)
        C::DmOpen(_)
        | C::DmClose(_)
        | C::DmList(_)
        | C::MemberSettingsGet(_)
        | C::MemberSettingsUpdate(_) => dms::route(ctx, command),
        // direct-message requests between members (§8.15.1)
        C::DmRequestSend(_)
        | C::DmRequestAccept(_)
        | C::DmRequestDecline(_)
        | C::DmRequestCancel(_)
        | C::DmRequestList(_)
        | C::DmBlockList(_)
        | C::DmBlockRemove(_) => dm_requests::route(ctx, command),
        // custom emoji and stickers (§8.16)
        C::ExpressionUpload(_)
        | C::ExpressionCreate(_)
        | C::ExpressionUpdate(_)
        | C::ExpressionDelete(_)
        | C::ExpressionFetch(_) => expressions::route(ctx, command),
        // AutoMod (§8.17)
        C::AutomodRulesList(_)
        | C::AutomodRulesCreate(_)
        | C::AutomodRulesUpdate(_)
        | C::AutomodRulesDelete(_) => automod::route(ctx, command),
    }
}
