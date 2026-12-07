//! One constructor per error code (§11), so the engine never builds error JSON by hand. Codes
//! with extra fields are in `extras.rs`.
//!
//! Messages are fixed English strings. Extras are typed values or protocol labels (field and
//! feature names), so nothing taken from a secret, a connection or another member can reach
//! the wire (§11).

use super::ErrorBody;
use crate::error_code::ErrorCode;

macro_rules! no_extras {
    ($($(#[$doc:meta])* $name:ident => $code:ident, $message:literal;)*) => {
        $(
            $(#[$doc])*
            #[must_use]
            pub fn $name() -> Self {
                Self::new(ErrorCode::$code, $message)
            }
        )*
    };
}

impl ErrorBody {
    /// A body with only `code` and `message`.
    #[must_use]
    pub fn new(code: ErrorCode, message: &'static str) -> Self {
        Self {
            code,
            message: message.to_owned(),
            extras: Box::default(),
        }
    }

    /// Replaces the default message with another fixed one.
    #[must_use]
    pub fn with_message(mut self, message: &'static str) -> Self {
        message.clone_into(&mut self.message);
        self
    }

    /// Whether a response carrying this error is stored as the idempotency record (§7.3).
    #[must_use]
    pub const fn is_recorded(&self) -> bool {
        self.code.is_recorded()
    }

    no_extras! {
        /// `UNSUPPORTED_COMMAND`: unknown `type`.
        unsupported_command => UnsupportedCommand, "unsupported command";
        /// `HELLO_REQUIRED`: a command before a successful `session.hello`.
        hello_required => HelloRequired, "session.hello required";
        /// `NOT_BOUND`: a bound-only command on an unbound connection.
        not_bound => NotBound, "connection is not bound";
        /// `WRONG_COMMUNITY`: `community_id` differs from the binding.
        wrong_community => WrongCommunity, "wrong community";
        /// `HOST_NOT_AUTHORIZED`: no valid delegation for the community.
        host_not_authorized => HostNotAuthorized, "host is not authorized for this community";
        /// `PENDING_APPROVAL`: the member is pending.
        pending_approval => PendingApproval, "membership is pending approval";
        /// `ADMISSION_CLOSED` (one code for every cause, so it is not an oracle).
        admission_closed => AdmissionClosed, "admission is closed";
        /// `NOT_FOUND` (missing and invisible are indistinguishable).
        not_found => NotFound, "not found";
        /// `INVITE_INVALID` (one code for every cause, so it is not an oracle).
        invite_invalid => InviteInvalid, "invitation is invalid";
        /// `BANNED`: sent once, then the session ends.
        banned => Banned, "member is banned";
        /// `QUERY_TIMEOUT`: a search ran out of its time budget; nothing was returned. Final:
        /// the same search would run out again, so clients do not retry it.
        query_timeout => QueryTimeout, "the search took too long; narrow it";
        /// `INTERNAL`: details are logged on the host, never sent.
        internal => Internal, "internal error";
    }
}
