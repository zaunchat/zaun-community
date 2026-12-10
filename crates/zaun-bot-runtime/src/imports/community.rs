//! `zaun:bot/community` → `member.*`. Reads of members need the `members` capability.
//!
//! SPEC: the protocol has no `channel.get`/`channel.list`/`role.get`/`role.list` commands;
//! channels and roles come with `sync.snapshot` (§10.1), so those four imports page through
//! its `channels` or `roles` part (the channels the bot can see).

use crate::prelude::*;

use crate::bindings::zaun::bot::community::Host;
use crate::bindings::zaun::bot::types::{Channel, Member, Role};
use crate::convert::inbound::objects::{channel, member, role};
use crate::link::host_error;

/// Most snapshot pages one call reads (100 items each).
const SNAPSHOT_PAGES: usize = 50;

impl State {
    /// Every item of the `sync.snapshot` part `part` (`roles` or `channels`).
    pub(crate) fn snapshot(&mut self, part: &str) -> Result<Vec<Value>, HostError> {
        let mut items = Vec::new();
        let mut after: Option<Value> = None;
        for _ in 0..SNAPSHOT_PAGES {
            let mut request = json!({ "part": part, "limit": 100 });
            if let Some(a) = after.take() {
                request["after"] = a;
            }
            let answer = self.send("sync.snapshot", None, &request)?;
            if let Some(list) = answer.get("items").and_then(Value::as_array) {
                items.extend(list.iter().cloned());
            }
            match answer.get("next").filter(|n| !n.is_null()) {
                Some(next) => after = Some(next.clone()),
                None => return Ok(items),
            }
        }
        Ok(items)
    }

    pub(crate) fn need_members(&self) -> Result<(), HostError> {
        if self.grants.capabilities.members {
            Ok(())
        } else {
            Err(self.refuse("members"))
        }
    }
}

impl State {
    /// One `member.list` page for `request`.
    fn members(&self, request: &Value) -> Result<Vec<Member>, HostError> {
        let answer = self.send("member.list", None, request)?;
        Ok(answer.list_of("members").iter().map(member).collect())
    }
}

impl Host for State {
    fn get_member(&mut self, member_id: String) -> Result<Member, HostError> {
        self.need_members()?;
        let answer = self.send("member.get", None, &json!({ "member_id": member_id }))?;
        Ok(member(&answer))
    }

    fn list_members(
        &mut self,
        after: Option<String>,
        limit: u32,
    ) -> Result<Vec<Member>, HostError> {
        self.need_members()?;
        let mut request = json!({ "limit": limit.clamp(1, 200) });
        if let Some(a) = after {
            request["after"] = Value::from(a);
        }
        self.members(&request)
    }

    fn get_channel(&mut self, channel_id: String) -> Result<Channel, HostError> {
        self.list_channels()?
            .into_iter()
            .find(|c| c.channel_id == channel_id)
            .ok_or_else(|| host_error("NOT_FOUND", None))
    }

    fn list_channels(&mut self) -> Result<Vec<Channel>, HostError> {
        Ok(self.snapshot("channels")?.iter().map(channel).collect())
    }

    fn get_role(&mut self, role_id: String) -> Result<Role, HostError> {
        self.list_roles()?
            .into_iter()
            .find(|r| r.role_id == role_id)
            .ok_or_else(|| host_error("NOT_FOUND", None))
    }

    fn list_roles(&mut self) -> Result<Vec<Role>, HostError> {
        Ok(self.snapshot("roles")?.iter().map(role).collect())
    }

    fn add_role(&mut self, member_id: String, role_id: String) -> Result<(), HostError> {
        let request = json!({ "member_id": member_id, "add": [role_id], "remove": [] });
        self.send("member.roles.update", None, &request).map(drop)
    }

    fn remove_role(&mut self, member_id: String, role_id: String) -> Result<(), HostError> {
        let request = json!({ "member_id": member_id, "add": [], "remove": [role_id] });
        self.send("member.roles.update", None, &request).map(drop)
    }

    fn timeout(
        &mut self,
        member_id: String,
        until: Option<u64>,
        reason: Option<String>,
    ) -> Result<(), HostError> {
        let mut request = json!({ "member_id": member_id, "until": until });
        if let Some(r) = reason {
            request["reason"] = Value::from(r);
        }
        self.send("member.timeout", None, &request).map(drop)
    }

    fn kick(&mut self, member_id: String, reason: Option<String>) -> Result<(), HostError> {
        let mut request = json!({ "member_id": member_id });
        if let Some(r) = reason {
            request["reason"] = Value::from(r);
        }
        self.send("member.kick", None, &request).map(drop)
    }

    fn set_display_name(&mut self, member_id: String, name: String) -> Result<(), HostError> {
        let request = json!({ "member_id": member_id, "display_name": name });
        self.send("member.update", None, &request).map(drop)
    }

    fn ban(
        &mut self,
        member_id: String,
        reason: Option<String>,
        delete_message_seconds: Option<u32>,
    ) -> Result<(), HostError> {
        let request = Obj::new()
            .set("member_id", member_id)
            .set("delete_messages_s", delete_message_seconds.unwrap_or(0))
            .opt("reason", reason);
        self.send("member.ban", None, &Value::from(request))
            .map(drop)
    }

    fn unban(&mut self, member_id: String, reason: Option<String>) -> Result<(), HostError> {
        let request = Obj::new().set("member_id", member_id).opt("reason", reason);
        self.send("member.unban", None, &Value::from(request))
            .map(drop)
    }

    fn search_members(&mut self, prefix: String, limit: u32) -> Result<Vec<Member>, HostError> {
        self.need_members()?;
        let request = json!({ "query": prefix, "limit": limit.clamp(1, 100) });
        self.members(&request)
    }

    fn members_with_role(
        &mut self,
        role_id: String,
        after: Option<String>,
        limit: u32,
    ) -> Result<Vec<Member>, HostError> {
        self.need_members()?;
        let request = Obj::new()
            .set("role_id", role_id)
            .opt("after", after)
            .set("limit", limit.clamp(1, 100));
        self.members(&Value::from(request))
    }
}
