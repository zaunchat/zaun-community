//! How a bot's imports reach the engine. The host implements [`HostLink`] over the bot's
//! in-process `bot:<id>` connection, so every call is an ordinary protocol command checked by
//! the permission engine (ADR-0019 §1).

use crate::prelude::*;

/// The bot's connection to its community, as the runtime sees it. Calls block until the
/// engine answers.
pub trait HostLink: Send + Sync {
    /// Sends the protocol command `kind` (`message.send`, `interaction.respond`, …) with
    /// `body` (JSON) and the envelope's `channel_id` (base64url) when the command is
    /// channel-scoped. Returns the response body JSON, or the error object JSON
    /// (`{code, message, field?, reason?, retry_after_ms?, …}`, specification §7.2, §11).
    ///
    /// # Errors
    /// The engine's error object, as JSON.
    fn command(&self, kind: &str, channel_id: Option<&str>, body: String)
    -> Result<String, String>;

    /// Uploads a file for the bot's next message in `channel_id` (`attachment.upload` plus
    /// the file transfer the host performs locally). Returns the attachment id.
    ///
    /// # Errors
    /// The engine's error object, as JSON.
    fn upload(
        &self,
        channel_id: &str,
        name: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> Result<String, String>;

    /// Bytes of attachment `attachment_id` of a message in `channel_id`
    /// (`attachment.download`, so the engine checks the bot may read it), from `offset`, at
    /// most `max`: the file's whole size and the bytes read. The host serves the copy it
    /// keeps (zaun:bot 1.1.0).
    ///
    /// # Errors
    /// The engine's error object, as JSON; `UNSUPPORTED{reason: relay_only}` for a file the
    /// host does not keep.
    fn download(
        &self,
        channel_id: &str,
        attachment_id: &str,
        offset: u64,
        max: u64,
    ) -> Result<(u64, Vec<u8>), String> {
        let _ = (channel_id, attachment_id, offset, max);
        Err(r#"{"code":"UNSUPPORTED","feature":"attachment.download"}"#.to_owned())
    }

    /// A voice call (capability `voice`, already checked): the host's voice participant for
    /// this bot carries it out (ADR-0020).
    ///
    /// # Errors
    /// The error object, as JSON (`{code, message, reason?}`).
    fn voice(&self, op: crate::voice::VoiceOp) -> Result<crate::voice::VoiceReply, String> {
        let _ = op;
        Err(r#"{"code":"UNSUPPORTED","feature":"voice"}"#.to_owned())
    }
}

/// A host error with `code` and an optional detail.
#[must_use]
pub fn host_error(code: &str, detail: Option<&str>) -> HostError {
    HostError {
        code: code.to_owned(),
        detail: detail.map(str::to_owned),
        retry_after_ms: None,
    }
}

/// The capability the bot lacks.
#[must_use]
pub fn not_granted(capability: &str) -> HostError {
    host_error("NOT_GRANTED", Some(capability))
}

/// An engine error object (JSON) as a WIT host error.
#[must_use]
pub fn parse_error(json: &str) -> HostError {
    let Ok(Value::Object(e)) = serde_json::from_str::<Value>(json) else {
        return host_error("INTERNAL", None);
    };
    let text = |k: &str| e.get(k).and_then(Value::as_str);
    let code = text("code").unwrap_or("INTERNAL");
    // An INTERNAL refusal carries no field; its message says what failed on the host side
    // (`no answer from the host`, `bot not connected`, …). So does a BAD_REQUEST the host
    // could not pin on one field (an id that does not decode deep in a body).
    let detail = ["reason", "field", "feature", "object", "category"]
        .into_iter()
        .find_map(&text)
        .or_else(|| text("message").filter(|_| matches!(code, "INTERNAL" | "BAD_REQUEST")))
        .map(str::to_owned);
    HostError {
        code: code.to_owned(),
        detail,
        retry_after_ms: e.get("retry_after_ms").and_then(Value::as_u64),
    }
}

/// Sends a command and parses its response body.
///
/// # Errors
/// The engine's refusal, or `INTERNAL` for an unreadable answer.
pub fn call(
    link: &dyn HostLink,
    kind: &str,
    channel_id: Option<&str>,
    body: &Value,
) -> Result<Value, HostError> {
    let answer = link
        .command(kind, channel_id, body.to_string())
        .map_err(|e| parse_error(&e))?;
    serde_json::from_str(&answer).map_err(|_| host_error("INTERNAL", Some("unreadable response")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_objects_map_to_host_errors() {
        let e = parse_error(
            r#"{"code":"RATE_LIMITED","message":"x","retry_after_ms":250,"scope":"member","category":"messages"}"#,
        );
        assert_eq!(e.code, "RATE_LIMITED");
        assert_eq!(e.retry_after_ms, Some(250));
        assert_eq!(e.detail.as_deref(), Some("messages"));
        let e = parse_error(r#"{"code":"FORBIDDEN","message":"x","reason":"hierarchy"}"#);
        assert_eq!(e.detail.as_deref(), Some("hierarchy"));
        assert_eq!(parse_error("garbage").code, "INTERNAL");
        let e = parse_error(r#"{"code":"INTERNAL","message":"no answer from the host"}"#);
        assert_eq!(e.detail.as_deref(), Some("no answer from the host"));
        let e = parse_error(r#"{"code":"NOT_FOUND","message":"not found"}"#);
        assert_eq!(e.detail, None);
        let e = parse_error(r#"{"code":"BAD_REQUEST","message":"bad request: invalid id"}"#);
        assert_eq!(e.detail.as_deref(), Some("bad request: invalid id"));
    }
}
