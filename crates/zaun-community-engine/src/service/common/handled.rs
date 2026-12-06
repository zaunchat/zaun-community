//! What a handler returns ([`Handled`]), and the two ways to build it: [`ok`] for a typed
//! body, [`not_yet`] for a command without a handler.

use serde::Serialize;
use zaun_community_protocol::envelope::ErrorBody;

use crate::service::ServiceError;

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
/// "not_implemented"}`. Replace the command's match arm in [`dispatch`](crate::service::dispatch) to implement it.
///
/// # Errors
/// Always.
pub fn not_yet() -> Handled {
    Err(ServiceError::Reply(ErrorBody::unsupported_feature(
        "not_implemented",
    )))
}
