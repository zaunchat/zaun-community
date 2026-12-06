//! [`BotControl`]: what answers the control socket's requests.

use serde_json::{Value, json};

use super::BotRequest;

/// What the running host does with operator requests. Answers are JSON objects; an object
/// with an `error` string is a refusal.
pub trait BotControl: Send + Sync + 'static {
    /// Handles one request.
    fn handle(&self, request: BotRequest) -> Value;
}

/// The answer before the bot runtime is wired in.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotWired;

impl BotControl for NotWired {
    fn handle(&self, _request: BotRequest) -> Value {
        json!({ "error": "bots not wired yet" })
    }
}

/// The refusal in an answer, if it is one.
#[must_use]
pub fn refusal(answer: &Value) -> Option<&str> {
    answer.get("error").and_then(Value::as_str)
}
