//! Command handlers (specification §8, §10), one file per command group, behind one
//! [`dispatch`] match. See `HANDLERS.md` for how to add one.
//!
//! A handler runs inside the command's single SQLite transaction with a [`Ctx`]. It returns
//! the response body as JSON, or a [`ServiceError`]: [`ServiceError::Reply`] carries the
//! error to answer (the transaction rolls back), [`ServiceError::Internal`] becomes
//! `INTERNAL` with no detail on the wire.

mod actor;
mod attachment;
mod audience;
mod audit;
pub(crate) mod bot;
mod budget;
mod chan;
mod channel;
mod channel_admin;
mod community;
mod community_admin;
mod community_create;
mod community_setup;
mod ctx;
mod defaults;
mod dm;
mod emit;
mod error;
mod event_json;
mod history_rule;
mod invite;
mod invite_join;
mod invite_link;
mod invite_redeem;
mod invite_uses;
mod ix;
mod member;
mod membership;
mod mentions;
mod message;
mod message_edit;
pub(crate) mod message_history;
mod migration;
mod moderation;
pub(crate) mod presence;
pub mod presence_state;
mod reaction;
mod role;
mod role_grants;
mod session;
mod signal;
mod sync;
mod sync_read;
mod sync_resume;
mod types;
mod views;
mod voice;
mod voice_keys_request;

pub use actor::{Actor, CommunityScope};
pub use attachment::{UploadOutcome, notify_uploader};
pub use audience::{
    Audience, resolve as resolve_audience, resolve_among as resolve_audience_among,
};
pub use chan::{ChannelView, floor_of, floor_or_head};
pub use community::{END_GRACE_MS, REMOVED_KEEP_MS};
pub(crate) use community_admin::adopt;
pub use community_admin::{AdoptError, Adopted};
pub use ctx::Ctx;
pub use error::{ServiceError, body_error, denial, refusal};
pub use event_json::{envelope as event_envelope, render as render_event};
pub(crate) use invite_link::{redact_response, restore_response};
pub(crate) use ix::timers::interaction_timers;
pub use migration::REAUTH_STALE_MS;
pub(crate) use moderation::lock_expire::moderation_tick;
pub(crate) use presence::status_timers;
pub use types::{EnvelopeInfo, HelloProof, HostInfo, LiveEvent, SessionChanges, SessionInfo};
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
    reaction::rx_scope::channel_agreement(ctx, command)?;
    match command {
        // session
        C::SessionHello(b) => session::hello(ctx, b),
        // community
        C::CommunityCreate(b) => community_create::create(ctx, b),
        C::CommunityGet(_) => community::get(ctx),
        C::CommunityLeave(_) => community::leave(ctx),
        C::CommunityIconGet(_)
        | C::CommunityRotations(_)
        | C::CommunityUpdate(_)
        | C::CommunityDescriptorPublish(_) => community_admin::route(ctx, command),
        // channel
        C::ChannelCreate(b) => channel::create(ctx, b),
        C::ChannelUpdate(_)
        | C::ChannelDelete(_)
        | C::ChannelReorder(_)
        | C::ChannelPermissionsUpdate(_) => channel_admin::route(ctx, command),
        // member
        C::MemberList(_)
        | C::MemberGet(_)
        | C::MemberUpdate(_)
        | C::MemberRolesUpdate(_)
        | C::MemberKick(_)
        | C::MemberBan(_)
        | C::MemberUnban(_)
        | C::MemberBans(_)
        | C::MemberTimeout(_) => member::route(ctx, command),
        // role
        C::RoleCreate(_) | C::RoleUpdate(_) | C::RoleDelete(_) | C::RoleReorder(_) => {
            role::route(ctx, command)
        }
        // message
        C::MessageSend(b) => message::send(ctx, b),
        C::MessageEdit(b) => message_edit::edit(ctx, b),
        C::MessageDelete(b) => message_edit::delete(ctx, b),
        C::MessageHistory(b) => message_history::history(ctx, b),
        C::ReactionAdd(_) | C::ReactionRemove(_) => reaction::route(ctx, command),
        C::AttachmentUpload(b) => attachment::upload(ctx, b),
        C::AttachmentDownload(b) => attachment::download(ctx, b),
        // invite
        C::InviteCreate(b) => invite::create(ctx, b),
        C::InviteRedeem(b) => invite_redeem::redeem(ctx, b),
        C::InviteRevoke(b) => invite::revoke(ctx, b),
        C::InviteList(b) => invite::list(ctx, b),
        C::InviteUses(_) => invite_uses::route(ctx, command),
        // audit
        C::AuditList(_) => audit::route(ctx, command),
        // sync
        C::SyncSnapshot(b) => sync::snapshot(ctx, b),
        C::SyncEvents(b) => sync_read::events(ctx, b),
        C::SyncResume(b) => sync_resume::resume(ctx, b),
        C::SyncAck(b) => sync::ack(ctx, b),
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
        | C::ReportResolve(_) => moderation::route(ctx, command),
        // voice
        C::VoiceJoin(b) => voice::join(ctx, b),
        C::VoiceLeave(_) => voice::leave(ctx),
        C::VoiceUpdate(b) => voice::update(ctx, b),
        C::VoiceSignal(b) => voice::signal(ctx, b),
        C::VoiceKeys(b) => voice::keys(ctx, b),
        C::VoiceKeysRequest(b) => voice_keys_request::request(ctx, b),
        C::VoiceModerate(b) => voice::moderate(ctx, b),
        // signals never get a response (§10.5); the pipeline drops them before dispatch.
        C::SignalTyping(_) | C::SignalPresence(_) => signal::route(ctx, command),
        // presence (§10.5) and custom status (§8.3)
        C::MemberStatusSet(b) => presence::set(ctx, b),
        C::PresenceList(_) => presence::list(ctx),
        // host migration
        C::MigrationReauth(b) => migration::reauth(ctx, b),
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
        | C::BotGet(_) => bot::route(ctx, command),
        // application commands and interactions (§8.14): BOTS-Y
        C::CommandSet(_)
        | C::CommandList(_)
        | C::InteractionCreate(_)
        | C::InteractionRespond(_)
        | C::InteractionFollowup(_)
        | C::InteractionOriginalEdit(_)
        | C::InteractionOriginalDelete(_) => ix::route(ctx, command),
        // direct messages (§8.15)
        C::DmOpen(_)
        | C::DmClose(_)
        | C::DmList(_)
        | C::MemberSettingsGet(_)
        | C::MemberSettingsUpdate(_) => dm::route(ctx, command),
    }
}
