//! The `zaun:bot` imports. Every call that touches the community is an ordinary protocol
//! command sent over the bot's connection ([`crate::link`]), so the engine checks it like
//! any member's; the runtime adds only the capability checks that are not permission bits.

mod audio;
mod community;
mod dms;
mod interactions;
mod local;
mod messages;
pub(crate) mod presence;
mod voice;

pub(crate) use interactions::set_commands;
pub(crate) use voice::voice_event;

use serde_json::Value;

use crate::bindings::zaun::bot::types::{self, HostError};
use crate::link::call;
use crate::state::State;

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
