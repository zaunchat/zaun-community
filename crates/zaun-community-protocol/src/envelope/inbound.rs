//! Staged parsing of a received command envelope (§1.1, §5.3, §7.1, §11, §12).
//!
//! Order: size ceiling → JSON object → frozen fields (`v`, `type`, `request_id`; failures get
//! `request_id: null`) → version → per-type size limit → remaining fields. Each failure maps
//! to one error body naming the field when known, and never echoes a received value.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use super::command_envelope::SIGNAL_PREFIX;
use super::{CommandEnvelope, ErrorBody, ResponseEnvelope, check_version, raw};
use crate::ids::RequestId;
use crate::limits::{MAX_COMMAND, MAX_FRAME};

/// A command the host rejects before dispatch; send [`Rejection::into_response`] back.
#[derive(Debug, Clone)]
pub struct Rejection {
    /// The command's `request_id` when it could be read, else `None` (`null`).
    pub request_id: Option<RequestId>,
    /// The error to answer with.
    pub error: ErrorBody,
}

impl Rejection {
    fn new(request_id: Option<RequestId>, error: ErrorBody) -> Self {
        Self { request_id, error }
    }

    /// The response envelope to send.
    #[must_use]
    pub fn into_response(self) -> ResponseEnvelope {
        ResponseEnvelope::error(self.request_id, self.error)
    }
}

/// The size limit of a command envelope of type `kind` (§12): [`MAX_COMMAND`], except
/// `community.create` and `community.descriptor.publish`, which may use the whole `max_frame`.
#[must_use]
pub fn command_limit(kind: &str) -> usize {
    match kind {
        "community.create" | "community.descriptor.publish" => MAX_FRAME,
        _ => MAX_COMMAND,
    }
}

/// Every field this version reads; the rest are ignored (§7). Duplicate keys are rejected.
#[derive(Deserialize)]
struct Fields<'a> {
    #[serde(borrow, default, deserialize_with = "raw::present")]
    v: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "raw::present", rename = "type")]
    kind: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "raw::present")]
    request_id: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "raw::present")]
    community_id: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "raw::present")]
    channel_id: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "raw::present")]
    body: Option<&'a RawValue>,
}

/// The top-level fields of a JSON object with nothing but whitespace after it.
fn object(text: &str) -> serde_json::Result<Fields<'_>> {
    let mut de = serde_json::Deserializer::from_str(text);
    let fields = raw::object_only(&mut de)?;
    de.end().map(|()| fields)
}

/// A frozen field (§1.1): its absence or wrong type is answered with `request_id: null`.
fn frozen<T: DeserializeOwned>(raw: Option<&RawValue>, name: &str) -> Result<T, Rejection> {
    raw.ok_or_else(|| ErrorBody::bad_request(Some(name)))
        .and_then(|r| raw::field(r, name))
        .map_err(|e| Rejection::new(None, e))
}

/// Parses a whole or reassembled command envelope `text`.
///
/// `negotiated` is the connection's negotiated version, `None` before a successful
/// `session.hello` (§1.1).
///
/// # Errors
/// A [`Rejection`] with `BAD_REQUEST` (malformed JSON, missing or ill-typed field, bad id
/// encoding, `request_id: null` outside `signal.*`), `UNSUPPORTED_VERSION` or
/// `PAYLOAD_TOO_LARGE`.
pub fn parse_command(text: &str, negotiated: Option<u16>) -> Result<CommandEnvelope, Rejection> {
    if text.len() > MAX_FRAME {
        return Err(Rejection::new(
            None,
            ErrorBody::payload_too_large(MAX_FRAME as u64),
        ));
    }
    let fields = object(text).map_err(|_| Rejection::new(None, ErrorBody::bad_request(None)))?;
    let v: u16 = frozen(fields.v, "v")?;
    let kind: String = frozen(fields.kind, "type")?;
    let request_id: Option<RequestId> = frozen(fields.request_id, "request_id")?;

    let reject = |e| Rejection::new(request_id, e);
    check_version(v, negotiated).map_err(reject)?;
    let limit = command_limit(&kind);
    if text.len() > limit {
        return Err(reject(ErrorBody::payload_too_large(limit as u64)));
    }
    if request_id.is_none() && !kind.starts_with(SIGNAL_PREFIX) {
        return Err(reject(ErrorBody::bad_request(Some("request_id"))));
    }
    Ok(CommandEnvelope {
        v,
        request_id,
        community_id: raw::optional(fields.community_id, "community_id").map_err(reject)?,
        channel_id: raw::optional(fields.channel_id, "channel_id").map_err(reject)?,
        body: raw::body_object(fields.body).map_err(reject)?,
        kind,
    })
}
