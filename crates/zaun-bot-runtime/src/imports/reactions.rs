//! `zaun:bot/reactions` (1.1.0) → `reaction.list`, `reaction.remove` (another member's) and
//! `reaction.clear` on the bot's connection (specification §8.5): the engine checks the
//! history rules, `MANAGE_MESSAGES` and the hierarchy as for any member.

use crate::prelude::*;

use crate::bindings::zaun::bot::reactions::Host;
use crate::convert::inbound::objects::ids;

impl Host for State {
    fn list(
        &mut self,
        channel_id: String,
        message_id: String,
        emoji: String,
        after: Option<String>,
        limit: u32,
    ) -> Result<Vec<String>, HostError> {
        let body = Obj::new()
            .set("message_id", message_id)
            .set("emoji", emoji)
            .opt("after", after)
            .set("limit", limit.clamp(1, 100));
        let answer = self.send("reaction.list", Some(&channel_id), &Value::from(body))?;
        Ok(ids(&answer, "member_ids"))
    }

    fn remove(
        &mut self,
        channel_id: String,
        message_id: String,
        emoji: String,
        member_id: String,
    ) -> Result<(), HostError> {
        let body = json!({ "message_id": message_id, "emoji": emoji, "member_id": member_id });
        self.send("reaction.remove", Some(&channel_id), &body)
            .map(drop)
    }

    fn clear(
        &mut self,
        channel_id: String,
        message_id: String,
        emoji: Option<String>,
    ) -> Result<(), HostError> {
        let body = Obj::new().set("message_id", message_id).opt("emoji", emoji);
        self.send("reaction.clear", Some(&channel_id), &Value::from(body))
            .map(drop)
    }
}
