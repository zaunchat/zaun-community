//! Sending a command on the bot's connection, and reading a response's `message_id`.

use crate::prelude::*;

use crate::bindings::zaun::bot::types;
use crate::link::call;

impl types::Host for State {}

impl State {
    /// Sends a command on the bot's connection.
    pub(crate) fn send(
        &self,
        kind: &str,
        channel_id: Option<&str>,
        body: &Value,
    ) -> Result<Value, HostError> {
        let start = crate::clock::now();
        let r = call(self.link.as_ref(), kind, channel_id, body);
        self.waited_since(start);
        r
    }
}

/// `{"message_id": …}` of a response, if present.
pub(crate) fn message_id(v: &Value) -> Option<String> {
    v.get("message_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
}
