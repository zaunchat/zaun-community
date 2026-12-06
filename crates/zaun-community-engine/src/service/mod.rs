//! Command handlers (specification §8, §10), one file per command group, behind one
//! [`dispatch`] match. See `HANDLERS.md` for how to add one.
//!
//! A handler runs inside the command's single SQLite transaction with a [`Ctx`]. It returns
//! the response body as JSON, or a [`ServiceError`]: [`ServiceError::Reply`] carries the
//! error to answer (the transaction rolls back), [`ServiceError::Internal`] becomes
//! `INTERNAL` with no detail on the wire.

pub(crate) mod attachments;
pub(crate) mod audit;
pub(crate) mod bots;
pub(crate) mod channels;
pub(crate) mod common;
pub(crate) mod community;
pub(crate) mod dms;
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
pub(crate) mod roles;
pub(crate) mod session;
pub(crate) mod signals;
pub(crate) mod sync;
pub(crate) mod voice;

pub use presence::state as presence_state;

pub use attachments::upload::{UploadOutcome, notify_uploader};
pub use channels::view::{ChannelView, floor_of, floor_or_head};
pub use common::actor::{Actor, CommunityScope};
pub use common::audience::{
    Audience, resolve as resolve_audience, resolve_among as resolve_audience_among,
};
pub use common::ctx::Ctx;
pub use common::error::{ServiceError, body_error, denial, refusal};
pub use common::event_json::{envelope as event_envelope, render as render_event};
pub use common::types::{
    EnvelopeInfo, HelloProof, HostInfo, LiveEvent, SessionChanges, SessionInfo,
};
pub(crate) use community::adopt;
pub use community::get::{END_GRACE_MS, REMOVED_KEEP_MS};
pub use community::{AdoptError, Adopted};
pub(crate) use interactions::timers::interaction_timers;
pub(crate) use invites::link::{redact_response, restore_response};
pub(crate) use lockdown::expire::moderation_tick;
pub use migration::reauth::REAUTH_STALE_MS;
pub(crate) use presence::set::status_timers;
pub use voice::{probe as voice_probe, reconcile as voice_reconcile, roster as voice_roster};

use serde::Serialize;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::ErrorBody;

/// What a handler returns: the response body, or why not.
pub type Handled = Result<serde_json::Value, ServiceError>;

/// Serialises a typed response body.
///
/// # Errors
/// [`ServiceError::Internal`] if serialisation fails.
pub fn ok<T: Serialize>(body: &T) -> Handled {
    Ok(serde_json::to_value(body)?)
}

/// The answer of every command not implemented yet: `UNSUPPORTED_FEATURE{feature:
/// "not_implemented"}`. Replace the command's match arm in [`dispatch`] to implement it.
///
/// # Errors
/// Always.
pub fn not_yet() -> Handled {
    Err(ServiceError::Reply(ErrorBody::unsupported_feature(
        "not_implemented",
    )))
}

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
        C::CommunityLeave(_) => community::get::leave(ctx),
        C::CommunityIconGet(_)
        | C::CommunityRotations(_)
        | C::CommunityUpdate(_)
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
        | C::MemberUpdate(_)
        | C::MemberRolesUpdate(_)
        | C::MemberKick(_)
        | C::MemberBan(_)
        | C::MemberUnban(_)
        | C::MemberBans(_)
        | C::MemberTimeout(_) => members::route(ctx, command),
        // role
        C::RoleCreate(_) | C::RoleUpdate(_) | C::RoleDelete(_) | C::RoleReorder(_) => {
            roles::route(ctx, command)
        }
        // message
        C::MessageSend(b) => messages::send::send(ctx, b),
        C::MessageEdit(b) => messages::edit::edit(ctx, b),
        C::MessageDelete(b) => messages::edit::delete(ctx, b),
        C::MessageHistory(b) => messages::history::history(ctx, b),
        C::ReactionAdd(_) | C::ReactionRemove(_) => reactions::route(ctx, command),
        C::AttachmentUpload(b) => attachments::upload::upload(ctx, b),
        C::AttachmentDownload(b) => attachments::upload::download(ctx, b),
        // invite
        C::InviteCreate(b) => invites::create::create(ctx, b),
        C::InviteRedeem(b) => invites::redeem::redeem(ctx, b),
        C::InviteRevoke(b) => invites::create::revoke(ctx, b),
        C::InviteList(b) => invites::create::list(ctx, b),
        C::InviteUses(_) => invites::uses::route(ctx, command),
        // audit
        C::AuditList(_) => audit::list::route(ctx, command),
        // sync
        C::SyncSnapshot(b) => sync::snapshot::snapshot(ctx, b),
        C::SyncEvents(b) => sync::events::events(ctx, b),
        C::SyncResume(b) => sync::resume::resume(ctx, b),
        C::SyncAck(b) => sync::snapshot::ack(ctx, b),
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
        C::LockdownGet(_)
        | C::LockdownEnable(_)
        | C::LockdownDisable(_)
        | C::ReportCreate(_)
        | C::ReportList(_)
        | C::ReportGet(_)
        | C::ReportReview(_)
        | C::ReportResolve(_) => lockdown::route(ctx, command),
        // voice
        C::VoiceJoin(b) => voice::join(ctx, b),
        C::VoiceLeave(_) => voice::leave(ctx),
        C::VoiceUpdate(b) => voice::update(ctx, b),
        C::VoiceSignal(b) => voice::signal(ctx, b),
        C::VoiceKeys(b) => voice::keys(ctx, b),
        C::VoiceKeysRequest(b) => voice::keys_request::request(ctx, b),
        C::VoiceModerate(b) => voice::moderate(ctx, b),
        // signals never get a response (§10.5); the pipeline drops them before dispatch.
        C::SignalTyping(_) | C::SignalPresence(_) => signals::route::route(ctx, command),
        // presence (§10.5) and custom status (§8.3)
        C::MemberStatusSet(b) => presence::set::set(ctx, b),
        C::PresenceList(_) => presence::set::list(ctx),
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
        | C::BotGet(_) => bots::route(ctx, command),
        // application commands and interactions (§8.14): BOTS-Y
        C::CommandSet(_)
        | C::CommandList(_)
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
    }
}
