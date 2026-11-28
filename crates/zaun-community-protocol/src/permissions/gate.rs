//! The membership state gate (permissions §3.0, specification §6.1 and §6.4).
//!
//! Runs before any permission is resolved. Commands are wire names such as `"message.send"`.

use crate::error_code::ErrorCode;
use crate::model::MembershipState;

/// Commands an unbound (negotiated) connection may send (specification §6.1, §8.1):
/// `community.rotations` too, naming the community in the envelope's `community_id` (the
/// chain is public and signed; a client needs it to verify a welcome before it can bind).
///
/// SPEC: §6.1 and the §7.1 `community_id` row still list only the other commands; §8.1 and
/// permissions.md §6 allow unbound `community.rotations`, and are followed here.
pub const UNBOUND_ALLOWED: &[&str] = &[
    "session.hello",
    "community.create",
    "invite.redeem",
    "membership.request",
    "community.rotations",
    "migration.reauth",
];

/// Commands that only make sense unbound; a bound connection gets `CONFLICT` (§6.1).
pub const UNBOUND_ONLY: &[&str] = &[
    "community.create",
    "invite.redeem",
    "membership.request",
    "migration.reauth",
];

/// Commands a `Pending` member may issue (specification §6.4, normative). `verification.*`
/// (P2, reserved) is not listed.
pub const PENDING_ALLOWED: &[&str] = &[
    "session.hello",
    "community.get",
    "community.icon.get",
    "community.rotations",
    "admission.policy.get",
    "community.leave",
    "sync.ack",
];

/// Commands a `Suspended` member may issue: the same as `Pending` (specification §6.4).
pub const SUSPENDED_ALLOWED: &[&str] = PENDING_ALLOWED;

/// Why the gate refused a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GateDenial {
    /// `NOT_BOUND`: no binding (unbound connection, or a member that left).
    NotBound,
    /// `CONFLICT`: an unbound-only command on a bound connection.
    AlreadyBound,
    /// `PENDING_APPROVAL`.
    PendingApproval,
    /// `SUSPENDED`.
    Suspended,
    /// `BANNED`.
    Banned,
}

impl GateDenial {
    /// The `reason` of the `CONFLICT` body, for [`GateDenial::AlreadyBound`].
    #[must_use]
    pub const fn conflict_reason(self) -> Option<&'static str> {
        match self {
            Self::AlreadyBound => Some("already_bound"),
            _ => None,
        }
    }

    /// The response code.
    #[must_use]
    pub const fn error_code(self) -> ErrorCode {
        match self {
            Self::NotBound => ErrorCode::NotBound,
            Self::AlreadyBound => ErrorCode::Conflict,
            Self::PendingApproval => ErrorCode::PendingApproval,
            Self::Suspended => ErrorCode::Suspended,
            Self::Banned => ErrorCode::Banned,
        }
    }
}

/// The gate for an unbound connection.
pub fn gate_unbound(command: &str) -> Result<(), GateDenial> {
    if UNBOUND_ALLOWED.contains(&command) {
        Ok(())
    } else {
        Err(GateDenial::NotBound)
    }
}

/// The gate for a connection bound to a member in `state`. `Probation` and `Active` pass
/// every bound command, which is then subject to its permissions.
pub fn gate(state: MembershipState, command: &str) -> Result<(), GateDenial> {
    match state {
        MembershipState::Banned => return Err(GateDenial::Banned),
        MembershipState::Left => return Err(GateDenial::NotBound),
        _ => {}
    }
    if UNBOUND_ONLY.contains(&command) {
        return Err(GateDenial::AlreadyBound);
    }
    match state {
        MembershipState::Pending if !PENDING_ALLOWED.contains(&command) => {
            Err(GateDenial::PendingApproval)
        }
        MembershipState::Suspended if !SUSPENDED_ALLOWED.contains(&command) => {
            Err(GateDenial::Suspended)
        }
        _ => Ok(()),
    }
}
