//! Enumerated extra-field values of error bodies (§11).

use serde::{Deserialize, Serialize};

/// `FORBIDDEN`, `CONFLICT` and `RATE_LIMITED` reasons (§11).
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
    /// (§8.15); or does not take direct-message requests from the actor (§8.15.1: requests
    /// off, or the actor blocked, which reads the same).
    DmsClosed,
    /// `FORBIDDEN`: the host keeps no files (`[attachments] keep = false`), so no upload or
    /// attachment can be kept, whatever the member's permissions (§8.5).
    NoStorage,
    /// `CONFLICT`: another custom emoji (or sticker) of the community has that name (§8.16).
    NameTaken,
    /// `RATE_LIMITED`: the same, or nearly the same, message was sent too often (§12).
    Duplicate,
    /// `RATE_LIMITED`: the sender kept sending before `retry_after_ms` and cools down (§12).
    Cooldown,
    /// `RATE_LIMITED`: the host is shedding bulk work under load (§12).
    Overload,
    /// `RATE_LIMITED`: the member has as many uploads in progress as it may (§12); one
    /// finishing, failing or expiring frees a slot.
    Concurrent,
    /// `RATE_LIMITED`: a bot spent one of its own budgets, or bots together their share of
    /// the host (§12).
    BotBudget,
}

/// The `reason` extra field (§11): a [`Reason`] code of `FORBIDDEN` and `CONFLICT`, or the
/// text a review bot gave for `BLOCKED` (§8.13 "Review"). A text that spells a known code
/// reads back as that code; [`ReasonField::as_str`] gives the wire text either way.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReasonField {
    /// A known code.
    Code(Reason),
    /// Free text (`BLOCKED`).
    Text(String),
}

impl ReasonField {
    /// The code, when this is one.
    #[must_use]
    pub const fn code(&self) -> Option<Reason> {
        match self {
            Self::Code(r) => Some(*r),
            Self::Text(_) => None,
        }
    }

    /// The text as it travels.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Code(r) => r.as_str(),
            Self::Text(t) => t,
        }
    }
}

impl From<Reason> for ReasonField {
    fn from(r: Reason) -> Self {
        Self::Code(r)
    }
}

impl Reason {
    /// The wire name (`"hierarchy"`, `"invalid_state"`, …).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hierarchy => "hierarchy",
            Self::Probation => "probation",
            Self::Lockdown => "lockdown",
            Self::RequestIdReused => "request_id_reused",
            Self::AlreadyMember => "already_member",
            Self::AlreadyHosted => "already_hosted",
            Self::OwnerCannotLeave => "owner_cannot_leave",
            Self::StaleRevision => "stale_revision",
            Self::AlreadyBound => "already_bound",
            Self::LimitReached => "limit_reached",
            Self::InvalidState => "invalid_state",
            Self::Ceiling => "ceiling",
            Self::Publisher => "publisher",
            Self::AlreadyInstalled => "already_installed",
            Self::DmsClosed => "dms_closed",
            Self::NoStorage => "no_storage",
            Self::NameTaken => "name_taken",
            Self::Duplicate => "duplicate",
            Self::Cooldown => "cooldown",
            Self::Overload => "overload",
            Self::Concurrent => "concurrent",
            Self::BotBudget => "bot_budget",
        }
    }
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
    /// `search`: `message.search` (§8.5).
    Search,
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
    /// `dms`: opening direct messages, a bot writing into one nobody answered (§8.15), and
    /// direct-message requests (§8.15.1).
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
