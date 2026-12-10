//! `zaun:bot/search` (1.1.0) → `message.search` on the bot's connection, with a member's
//! visibility rules (specification §8.5). It needs `message_content`: a hit reveals text.

use crate::prelude::*;

use crate::bindings::zaun::bot::search::{Host, SearchPage, SearchQuery};
use crate::convert::inbound::message::message;

/// A non-empty list as JSON, or nothing.
fn list(v: Vec<String>) -> Option<Value> {
    (!v.is_empty()).then(|| Value::from(v))
}

impl Host for State {
    fn messages(&mut self, q: SearchQuery) -> Result<SearchPage, HostError> {
        if !self.grants.capabilities.message_content {
            return Err(self.refuse("message_content"));
        }
        let body = Obj::new()
            .opt("content", q.content)
            .opt("author_ids", list(q.author_ids))
            .opt("mentions", list(q.mentions))
            .opt("has", list(q.has))
            .opt("channel_ids", list(q.channel_ids))
            .opt("author_type", q.author_type)
            .opt("before", q.before)
            .opt("after", q.after)
            .opt("sort", q.sort)
            .opt("limit", q.limit.map(|l| l.clamp(1, 25)))
            .opt("cursor", q.cursor);
        let answer = self.send("message.search", None, &Value::from(body))?;
        Ok(SearchPage {
            messages: answer
                .list_of("hits")
                .iter()
                .map(|h| message(h.get("message").unwrap_or(&Value::Null), "", 0, 0))
                .collect(),
            total: u32::try_from(answer.u64_of("total")).unwrap_or(u32::MAX),
            total_capped: answer.bool_of("total_capped"),
            next: answer.opt_str("next"),
        })
    }
}
