//! `zaun:bot/access` (1.1.0) → `member.permissions`: the engine computes the effective
//! permissions (roles, overrides, timeouts, lockdowns) as its permission checks do
//! (permissions §3). Another member's need the `members` capability, as `get-member` does;
//! the bot's own (`member_id` left out: the actor) need nothing.

use crate::prelude::*;

use crate::bindings::zaun::bot::access::Host;
use crate::link::host_error;

impl State {
    fn permissions(
        &self,
        member_id: Option<String>,
        channel_id: Option<String>,
    ) -> Result<u64, HostError> {
        let body = Obj::new()
            .opt("member_id", member_id)
            .opt("channel_id", channel_id);
        let answer = self.send("member.permissions", None, &Value::from(body))?;
        answer
            .opt_u64("permissions")
            .ok_or_else(|| host_error("INTERNAL", Some("unreadable response")))
    }
}

impl Host for State {
    fn permissions_of(
        &mut self,
        member_id: String,
        channel_id: Option<String>,
    ) -> Result<u64, HostError> {
        if !self.grants.capabilities.members {
            return Err(self.refuse("members"));
        }
        self.permissions(Some(member_id), channel_id)
    }

    fn my_permissions(&mut self, channel_id: Option<String>) -> Result<u64, HostError> {
        self.permissions(None, channel_id)
    }
}
