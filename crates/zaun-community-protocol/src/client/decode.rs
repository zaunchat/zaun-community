//! Typed decoding of response bodies.

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use crate::command::Body;

/// Decodes a successful response body as the response type of command `B`.
///
/// ```ignore
/// let sent = decode_response::<message::Send>(&raw)?; // message::Sent
/// ```
///
/// # Errors
/// The body does not match `B::Response`.
pub fn decode_response<B: Body>(body: &RawValue) -> serde_json::Result<B::Response>
where
    B::Response: DeserializeOwned,
{
    serde_json::from_str(body.get())
}
