//! Enumerated extra-field values of error bodies (§11).

use serde::{Deserialize, Serialize};

/// `FORBIDDEN` and `CONFLICT` reasons (§11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// `FORBIDDEN`: a management-hierarchy check failed.
    Hierarchy,
    /// `FORBIDDEN`: newcomer restrictions (probation, waiting period).
    Probation,
    /// `FORBIDDEN`: an emergency lockdown restriction.
    Lockdown,
    /// `CONFLICT`: a `request_id` reused with another `type` or body (§7.3).
    RequestIdReused,
    /// `CONFLICT`: already a member.
    AlreadyMember,
    /// `CONFLICT`: the community is already hosted.
    AlreadyHosted,
    /// `CONFLICT`: the owner cannot leave.
    OwnerCannotLeave,
    /// `CONFLICT`: a signed object's revision is stale.
    StaleRevision,
    /// `CONFLICT`: the connection is already bound.
    AlreadyBound,
    /// `CONFLICT`: a count limit was reached.
    LimitReached,
    /// `CONFLICT`: the subject is in a state the command does not apply to (suspending a
    /// `pending` member, restoring one that is not `suspended`, reviewing a closed report).
    InvalidState,
    /// `FORBIDDEN`: grants beyond the operator's ceiling or the manifest's request (§8.13).
    Ceiling,
    /// `FORBIDDEN`: a bot update signed by another publisher (§8.13).
    Publisher,
    /// `CONFLICT`: the bot's `app_id` is installed already (§8.13).
    AlreadyInstalled,
    /// `FORBIDDEN`: the member does not take direct messages from bots, or closed this one
    /// (§8.15).
    DmsClosed,
    /// `FORBIDDEN`: the host keeps no files (`[attachments] keep = false`), so no upload or
    /// attachment can be kept, whatever the member's permissions (§8.5).
    NoStorage,
}

/// `RATE_LIMITED` scope (§11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateScope {
    /// `connection`.
    Connection,
    /// `member`.
    Member,
    /// `invite`.
    Invite,
    /// `channel`.
    Channel,
    /// `community`.
    Community,
    /// `host`.
    Host,
}

/// `RATE_LIMITED` category (§11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateCategory {
    /// `commands`.
    Commands,
    /// `membership_request`.
    MembershipRequest,
    /// `invite_redeem`.
    InviteRedeem,
    /// `messages`.
    Messages,
    /// `attachments`.
    Attachments,
    /// `history`.
    History,
    /// `sync`.
    Sync,
    /// `reactions`.
    Reactions,
    /// `mentions`.
    Mentions,
    /// `voice`.
    Voice,
    /// `community_create`.
    CommunityCreate,
    /// `reports`.
    Reports,
    /// `dms`: opening direct messages, and a bot writing into one nobody answered (§8.15).
    Dms,
    /// `interactions`: `interaction.create` (§8.14, §12).
    Interactions,
    /// `hello`: `session.hello`, whose welcome the host signs (§6.2).
    Hello,
    /// `profile`: changes every online member is told about (`member.status.set`, one's own
    /// `member.update`).
    Profile,
    /// `moderation`: kick, ban, unban, timeout, role assignment, lockdown, reports,
    /// approvals and rejections, and deleting another member's message (§12). Limited per
    /// member and host-wide only, never per community, so a raid cannot drain it.
    Moderation,
}
