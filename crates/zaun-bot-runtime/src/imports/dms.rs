//! `zaun:bot/dms` → `dm.open`, `dm.close`, `dm.list` (capability `dms`, §8.15).

use serde_json::{Value, json};

use crate::bindings::zaun::bot::dms::Host;
use crate::bindings::zaun::bot::types::{Channel, HostError};
use crate::convert::in_objects::channel;
use crate::link::not_granted;
use crate::state::State;

impl State {
    /// `dm.open`, for the `messages.dm` and `dms.open` imports.
    pub(crate) fn open_dm(&self, member_id: &str) -> Result<Value, HostError> {
        if !self.grants.capabilities.dms {
            return Err(not_granted("dms"));
        }
        self.send("dm.open", None, &json!({ "member_id": member_id }))
    }
}

impl Host for State {
    fn open(&mut self, member_id: String) -> Result<Channel, HostError> {
        self.open_dm(&member_id).map(|v| channel(&v))
    }

    fn close(&mut self, channel_id: String) -> Result<(), HostError> {
        self.send("dm.close", None, &json!({ "channel_id": channel_id }))
            .map(drop)
    }

    fn list_open(&mut self) -> Result<Vec<Channel>, HostError> {
        let answer = self.send("dm.list", None, &json!({}))?;
        let list = answer.get("channels").and_then(Value::as_array);
        Ok(list.into_iter().flatten().map(channel).collect())
    }
}
