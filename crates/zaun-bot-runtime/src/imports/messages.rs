//! `zaun:bot/messages` → `message.*`, `reaction.*`, `channel.pins`, `attachment.upload`.

use crate::prelude::*;

use super::message_id;
use crate::bindings::zaun::bot::messages::Host;
use crate::bindings::zaun::bot::types::{Message, MessageBody, PinnedMessage};
use crate::convert::inbound::message::message;
use crate::convert::outbound::message::{body, edit_body};
use crate::link::{host_error, parse_error};

impl Host for State {
    fn send(
        &mut self,
        channel_id: String,
        b: MessageBody,
        reply_to: Option<String>,
    ) -> Result<String, HostError> {
        let request = Value::from(body(&b).opt("reply_to", reply_to));
        let answer = State::send(self, "message.send", Some(&channel_id), &request)?;
        message_id(&answer).ok_or_else(|| host_error("INTERNAL", Some("no message id")))
    }

    fn edit(
        &mut self,
        channel_id: String,
        message_id: String,
        b: MessageBody,
    ) -> Result<(), HostError> {
        let request = Value::from(edit_body(&b).set("message_id", message_id));
        State::send(self, "message.edit", Some(&channel_id), &request).map(drop)
    }

    fn delete(&mut self, channel_id: String, message_id: String) -> Result<(), HostError> {
        State::send(
            self,
            "message.delete",
            Some(&channel_id),
            &json!({ "message_id": message_id }),
        )
        .map(drop)
    }

    fn react(
        &mut self,
        channel_id: String,
        message_id: String,
        emoji: String,
    ) -> Result<(), HostError> {
        let request = json!({ "message_id": message_id, "emoji": emoji });
        State::send(self, "reaction.add", Some(&channel_id), &request).map(drop)
    }

    fn unreact(
        &mut self,
        channel_id: String,
        message_id: String,
        emoji: String,
    ) -> Result<(), HostError> {
        let request = json!({ "message_id": message_id, "emoji": emoji });
        State::send(self, "reaction.remove", Some(&channel_id), &request).map(drop)
    }

    fn history(
        &mut self,
        channel_id: String,
        before: Option<u64>,
        limit: u32,
    ) -> Result<Vec<Message>, HostError> {
        let mut request = json!({ "limit": limit.clamp(1, 100) });
        if let Some(b) = before {
            request["before"] = Value::from(b);
        }
        let answer = State::send(self, "message.history", Some(&channel_id), &request)?;
        let list = answer
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(list.iter().map(|m| message(m, &channel_id, 0, 0)).collect())
    }

    fn bulk_delete(
        &mut self,
        channel_id: String,
        message_ids: Vec<String>,
    ) -> Result<Vec<String>, HostError> {
        let request = json!({ "message_ids": message_ids });
        let answer = State::send(self, "message.bulk_delete", Some(&channel_id), &request)?;
        Ok(crate::convert::inbound::objects::ids(
            &answer,
            "message_ids",
        ))
    }

    fn pin(&mut self, channel_id: String, message_id: String) -> Result<(), HostError> {
        let request = json!({ "message_id": message_id });
        State::send(self, "message.pin", Some(&channel_id), &request).map(drop)
    }

    fn unpin(&mut self, channel_id: String, message_id: String) -> Result<(), HostError> {
        let request = json!({ "message_id": message_id });
        State::send(self, "message.unpin", Some(&channel_id), &request).map(drop)
    }

    fn pins(
        &mut self,
        channel_id: String,
        before: Option<u64>,
        limit: u32,
    ) -> Result<Vec<PinnedMessage>, HostError> {
        let request = Value::from(
            Obj::new()
                .set("limit", limit.clamp(1, 50))
                .opt("before", before),
        );
        let answer = State::send(self, "channel.pins", Some(&channel_id), &request)?;
        let list = answer
            .get("pins")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(list
            .iter()
            .map(|p| PinnedMessage {
                pinned_at: p.u64_of("pinned_at"),
                pinned_by: p.str_of("pinned_by"),
                message: message(p.get("message").unwrap_or(&Value::Null), &channel_id, 0, 0),
            })
            .collect())
    }

    fn upload(
        &mut self,
        channel_id: String,
        name: String,
        mime: String,
        bytes: Vec<u8>,
    ) -> Result<String, HostError> {
        if !self.grants.capabilities.attachments {
            return Err(self.refuse("attachments"));
        }
        let start = crate::clock::now();
        let r = self
            .link
            .upload(&channel_id, &name, &mime, bytes)
            .map_err(|e| parse_error(&e));
        self.waited_since(start);
        r
    }

    fn dm(&mut self, member_id: String, b: MessageBody) -> Result<(String, String), HostError> {
        let dm = self.open_dm(&member_id)?;
        let channel_id = dm
            .get("channel_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| host_error("INTERNAL", Some("no channel id")))?;
        let answer = State::send(
            self,
            "message.send",
            Some(&channel_id),
            &Value::from(body(&b)),
        )?;
        let id =
            message_id(&answer).ok_or_else(|| host_error("INTERNAL", Some("no message id")))?;
        Ok((channel_id, id))
    }

    fn get(&mut self, channel_id: String, message_id: String) -> Result<Message, HostError> {
        let request = json!({ "message_id": message_id });
        let answer = State::send(self, "message.get", Some(&channel_id), &request)?;
        Ok(message(&answer, &channel_id, 0, 0))
    }
}
