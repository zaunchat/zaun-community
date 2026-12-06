//! Membership and admission (specification §8.9, §6.4): `membership.request`, `.approve`,
//! `.reject`, `.suspend`, `.restore`, `.pending`, `admission.policy.get`/`.update`. The
//! timers (probation end, pending expiry, suspension end) run from `tick.rs`; rate limits
//! and the pending cap are enforced by the pipeline.

pub(crate) mod admission;
pub(crate) mod approve;
pub(crate) mod defaults;
pub(crate) mod pending;
pub(crate) mod policy;
pub(crate) mod queue;
pub(crate) mod reject;
pub(crate) mod request;
pub(crate) mod restore;
pub(crate) mod suspend;
pub(crate) mod timer_item;
pub(crate) mod timer_notify;
pub(crate) mod timers;
pub(crate) mod transitions;
pub(crate) mod view;

pub(crate) use admission::load as admission_policy;
pub(crate) use view::moderated;
use zaun_community_protocol::command::Command;

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(
    ctx: &mut crate::service::Ctx<'_>,
    command: &Command,
) -> crate::service::Handled {
    use Command as C;
    match command {
        C::MembershipRequest(b) => request::request(ctx, b),
        C::MembershipApprove(b) => approve::approve(ctx, b),
        C::MembershipReject(b) => reject::reject(ctx, b),
        C::MembershipSuspend(b) => suspend::suspend(ctx, b),
        C::MembershipRestore(b) => restore::restore(ctx, b),
        C::MembershipPending(b) => pending::pending(ctx, b),
        C::AdmissionPolicyGet(_) => policy::get(ctx),
        C::AdmissionPolicyUpdate(b) => policy::update(ctx, b),
        _ => crate::service::not_yet(),
    }
}
