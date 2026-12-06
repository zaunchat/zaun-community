//! Response envelope (host → client, §7.2).

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::value::RawValue;

use super::{ErrorBody, raw};
use crate::ids::RequestId;
use crate::limits::PROTOCOL_VERSION;

/// The `type` of every response envelope.
pub const RESPONSE_TYPE: &str = "response";

/// The result carried by a response.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// `"ok": true` with the command's response body.
    Ok(Box<RawValue>),
    /// `"ok": false` with an error object.
    Err(ErrorBody),
}

/// `{ "v", "type": "response", "request_id", "ok", "body" | "error" }` (§7.2).
///
/// `request_id` is `null` when the command's id could not be read (§5.3).
#[derive(Debug, Clone)]
pub struct ResponseEnvelope {
    /// Envelope version.
    pub v: u16,
    /// The command's `request_id`, or `None` (`null`).
    pub request_id: Option<RequestId>,
    /// Success body or error.
    pub outcome: Outcome,
}

impl ResponseEnvelope {
    /// A success response at [`PROTOCOL_VERSION`].
    #[must_use]
    pub fn ok(request_id: RequestId, body: Box<RawValue>) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            request_id: Some(request_id),
            outcome: Outcome::Ok(body),
        }
    }

    /// A success response whose body is serialised from `body`.
    ///
    /// # Errors
    /// `body` fails to serialise as JSON.
    pub fn ok_json<T: Serialize>(request_id: RequestId, body: &T) -> serde_json::Result<Self> {
        serde_json::value::to_raw_value(body).map(|raw| Self::ok(request_id, raw))
    }

    /// An error response at [`PROTOCOL_VERSION`].
    #[must_use]
    pub fn error(request_id: Option<RequestId>, error: ErrorBody) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            request_id,
            outcome: Outcome::Err(error),
        }
    }

    /// The error, if this is a failure.
    #[must_use]
    pub fn error_body(&self) -> Option<&ErrorBody> {
        match &self.outcome {
            Outcome::Ok(_) => None,
            Outcome::Err(e) => Some(e),
        }
    }

    /// Whether this response is stored as the idempotency record (§7.3): every success and
    /// every error except `BUSY`, `RATE_LIMITED`, `INTERNAL` and `SLOWMODE_ACTIVE`.
    #[must_use]
    pub fn is_recorded(&self) -> bool {
        self.error_body().is_none_or(ErrorBody::is_recorded)
    }
}

#[derive(Serialize)]
struct WireOut<'a> {
    v: u16,
    #[serde(rename = "type")]
    kind: &'static str,
    request_id: Option<&'a RequestId>,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a ErrorBody>,
}

impl Serialize for ResponseEnvelope {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (body, error) = match &self.outcome {
            Outcome::Ok(body) => (Some(&**body), None),
            Outcome::Err(e) => (None, Some(e)),
        };
        WireOut {
            v: self.v,
            kind: RESPONSE_TYPE,
            request_id: self.request_id.as_ref(),
            ok: error.is_none(),
            body,
            error,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for ResponseEnvelope {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let wire: Wire = raw::object_only(d)?;
        Self::try_from(wire).map_err(D::Error::custom)
    }
}

#[derive(Deserialize)]
struct Wire {
    v: u16,
    #[serde(rename = "type")]
    kind: String,
    #[serde(deserialize_with = "raw::nullable")]
    request_id: Option<RequestId>,
    ok: bool,
    #[serde(default)]
    body: Option<Box<RawValue>>,
    #[serde(default)]
    error: Option<ErrorBody>,
}

impl TryFrom<Wire> for ResponseEnvelope {
    type Error = &'static str;

    fn try_from(w: Wire) -> Result<Self, Self::Error> {
        if w.kind != RESPONSE_TYPE {
            return Err("not a response envelope");
        }
        let outcome = match (w.ok, w.body, w.error) {
            (true, Some(body), _) if body.get().starts_with('{') => Outcome::Ok(body),
            (false, _, Some(error)) => Outcome::Err(error),
            _ => return Err("response without a matching body or error"),
        };
        Ok(Self {
            v: w.v,
            request_id: w.request_id,
            outcome,
        })
    }
}
