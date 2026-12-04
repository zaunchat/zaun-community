//! `zaun:bot/community` → `member.*`. Reads of members need the `members` capability.
//!
//! SPEC: the protocol has no `channel.get`/`channel.list`/`role.get`/`role.list` commands
//! (channels and roles come with `sync.snapshot`), so those four imports answer
//! `UNSUPPORTED` until the host offers them.

use serde_json::{Value, json};

use crate::bindings::zaun::bot::community::Host;
use crate::bindings::zaun::bot::types::{Channel, HostError, Member, Role};
use crate::convert::in_objects::member;
use crate::link::{host_error, not_granted};
use crate::state::State;

fn unsupported<T>() -> Result<T, HostError> {
    Err(host_error(
        "UNSUPPORTED",
        Some("not offered by the host yet"),
    ))
}

impl State {
    fn need_members(&self) -> Result<(), HostError> {
        if self.grants.capabilities.members {
            Ok(())
        } else {
            Err(not_granted("members"))
        }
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
        let answer = self.send("member.list", None, &request)?;
        let list = answer
            .get("members")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(list.iter().map(member).collect())
    }

    fn get_channel(&mut self, _channel_id: String) -> Result<Channel, HostError> {
        unsupported()
    }

    fn list_channels(&mut self) -> Result<Vec<Channel>, HostError> {
        unsupported()
    }

    fn get_role(&mut self, _role_id: String) -> Result<Role, HostError> {
        unsupported()
    }

    fn list_roles(&mut self) -> Result<Vec<Role>, HostError> {
        unsupported()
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
}
