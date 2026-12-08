//! What the session remembers from the events members see (channel names, display names,
//! where each message is), and how it labels each event it writes.

use serde_json::{Value, json};

use super::session::Session;

/// Messages remembered for clicks before the oldest are forgotten.
const MESSAGES_KEPT: usize = 10_000;

impl Session<'_> {
    /// Learns names and message places from `e`.
    pub(super) fn track(&mut self, e: &Value) {
        let body = &e["body"];
        let kind = e["type"].as_str().unwrap_or_default();
        // Before the install answers, any bot's registration is ours: it is the only one.
        let ours = self.installed.as_ref().map(|i| i.bot_id.to_b64());
        if kind == "command.updated"
            && ours.is_none_or(|b| Some(b.as_str()) == body["bot_id"].as_str())
        {
            self.registrations += 1;
        }
        if kind.starts_with("channel.")
            && let (Some(id), Some(name)) = (body["channel_id"].as_str(), body["name"].as_str())
        {
            self.channels.insert(name.to_owned(), id.to_owned());
        }
        if kind.starts_with("member.")
            && let Some(id) = body["member_id"].as_str()
        {
            let name = body["profile"]["display_name"].as_str();
            if let Some(name) = name.or_else(|| body["display_name"].as_str()) {
                self.names.insert(id.to_owned(), name.to_owned());
            }
        }
        if self.message_channels.len() > MESSAGES_KEPT {
            self.message_channels.clear();
        }
        if let (Some(m), Some(ch)) = (body["message_id"].as_str(), e["channel_id"].as_str()) {
            self.message_channels.insert(m.to_owned(), ch.to_owned());
        }
        // A private answer lives in the channel its interaction was made in.
        if let (Some(m), Some(i)) = (
            body["message"]["message_id"].as_str(),
            body["interaction_id"].as_str(),
        ) && let Some(ch) = self.interaction_channels.get(i).cloned()
        {
            self.message_channels.insert(m.to_owned(), ch);
        }
    }

    /// `e` as member `who` saw it, with its channel's and author's names when known.
    pub(super) fn describe(&self, who: usize, e: Value) -> Value {
        let channel = e["channel_id"]
            .as_str()
            .and_then(|id| self.channel_name(id));
        let author = [&e["body"]["author_id"], &e["body"]["message"]["author_id"]]
            .into_iter()
            .find_map(Value::as_str)
            .and_then(|id| self.names.get(id).cloned());
        let mut line = json!({"to": self.members.get(who).map(|m| m.name.clone()), "event": e});
        if let Some(c) = channel {
            line["channel"] = json!(c);
        }
        if let Some(a) = author {
            line["author"] = json!(a);
        }
        line
    }

    /// The name of channel `id`.
    pub(super) fn channel_name(&self, id: &str) -> Option<String> {
        self.channels
            .iter()
            .find(|(_, v)| v.as_str() == id)
            .map(|(k, _)| k.clone())
    }

    /// The id of channel `name` (with or without `#`), or `name` itself when it is an id.
    pub(super) fn channel_id(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches('#');
        if let Some(id) = self.channels.get(name) {
            return Some(id.clone());
        }
        self.channels.values().find(|v| v.as_str() == name).cloned()
    }

    /// The id of member `name` ("you", "@tester", the bot's name) or `name` when it is an id.
    pub(super) fn member_id(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches('@');
        self.names
            .iter()
            .find(|(id, n)| n.eq_ignore_ascii_case(name) || id.as_str() == name)
            .map(|(id, _)| id.clone())
    }
}
