//! Membership and admission (specification §8.9, §6.4): `membership.request`, `.approve`,
//! `.reject`, `.suspend`, `.restore`, `.pending`, `admission.policy.get`/`.update`. The
//! timers (probation end, pending expiry, suspension end) run from `tick.rs`; rate limits
//! and the pending cap are enforced by the pipeline.

#[path = "mbr_decide.rs"]
mod mbr_decide;
#[path = "mbr_policy.rs"]
mod mbr_policy;
#[path = "mbr_queue.rs"]
mod mbr_queue;
#[path = "mbr_request.rs"]
mod mbr_request;
#[path = "mbr_sql.rs"]
mod mbr_sql;
#[path = "mbr_store.rs"]
mod mbr_store;
#[path = "mbr_suspend.rs"]
mod mbr_suspend;
#[path = "mbr_view.rs"]
mod mbr_view;

pub(super) use mbr_store::load as admission_policy;
pub(super) use mbr_view::moderated;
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
        C::MembershipRequest(b) => mbr_request::request(ctx, b),
        C::MembershipApprove(b) => mbr_decide::approve(ctx, b),
        C::MembershipReject(b) => mbr_decide::reject(ctx, b),
        C::MembershipSuspend(b) => mbr_suspend::suspend(ctx, b),
        C::MembershipRestore(b) => mbr_suspend::restore(ctx, b),
        C::MembershipPending(b) => mbr_suspend::pending(ctx, b),
        C::AdmissionPolicyGet(_) => mbr_policy::get(ctx),
        C::AdmissionPolicyUpdate(b) => mbr_policy::update(ctx, b),
        _ => crate::service::not_yet(),
    }
}
