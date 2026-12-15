//! `zaun:bot/channels` (1.0.0) → `channel.create`, `channel.update`, `channel.delete` and
//! `channel.permissions.update` on the bot's connection, so the engine checks
//! `MANAGE_CHANNELS`, `MANAGE_ROLES`, the hierarchy and the bits the bot holds as for any
//! member (specification §8.2, permissions §4.4). `overrides` reads the channel from
//! `sync.snapshot`, as `community.get-channel` does.

use crate::prelude::*;

use crate::bindings::zaun::bot::channels::Host;
use crate::bindings::zaun::bot::types::{
    Channel, ChannelEdit, NewChannel, OverrideTarget, PermissionOverride,
};
use crate::convert::inbound::objects::channel;
use crate::convert::kind_out;
use crate::link::host_error;

/// An override target on the wire: `{"t": "role" | "member", "c": id}`.
fn target(t: OverrideTarget) -> Value {
    match t {
        OverrideTarget::Role(id) => json!({ "t": "role", "c": id }),
        OverrideTarget::Member(id) => json!({ "t": "member", "c": id }),
    }
}

/// An override on the wire; permission bits are canonical decimal strings.
fn wire(o: PermissionOverride) -> Value {
    json!({
        "target": target(o.target),
        "allow": o.allow.to_string(),
        "deny": o.deny.to_string(),
    })
}

/// An override as the host reports it; `None` for a target it does not know.
fn read(v: &Value) -> Option<PermissionOverride> {
    let t = v.get("target")?;
    let id = t.get("c")?.as_str()?.to_owned();
    let target = match t.get("t")?.as_str()? {
        "role" => OverrideTarget::Role(id),
        "member" => OverrideTarget::Member(id),
        _ => return None,
    };
    Some(PermissionOverride {
        target,
        allow: v.u64_of("allow"),
        deny: v.u64_of("deny"),
    })
}

impl Host for State {
    fn create(&mut self, c: NewChannel) -> Result<Channel, HostError> {
        let body = Obj::new()
            .set("kind", kind_out(&c.kind))
            .set("name", c.name)
            .opt("topic", c.topic)
            .opt("parent_id", c.parent_id)
            .opt("position", c.position)
            .opt("slowmode_s", c.slowmode_s)
            .opt(
                "overrides",
                c.overrides
                    .map(|list| Value::Array(list.into_iter().map(wire).collect())),
            );
        let answer = self.send("channel.create", None, &Value::from(body))?;
        Ok(channel(&answer))
    }

    fn edit(&mut self, channel_id: String, e: ChannelEdit) -> Result<Channel, HostError> {
        let body = Obj::new()
            .opt("name", e.name)
            .opt("topic", e.topic)
            .opt("parent_id", e.parent_id)
            .opt("slowmode_s", e.slowmode_s)
            .opt("locked", e.locked)
            .opt("sync_with_parent", e.sync_with_parent);
        let answer = self.send("channel.update", Some(&channel_id), &Value::from(body))?;
        Ok(channel(&answer))
    }

    fn encrypted(&mut self, channel_id: String) -> Result<bool, HostError> {
        let found = self
            .snapshot("channels")?
            .into_iter()
            .find(|c| c.get("channel_id").and_then(Value::as_str) == Some(&channel_id))
            .ok_or_else(|| host_error("NOT_FOUND", None))?;
        Ok(found
            .get("encrypted")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    fn create_encrypted(&mut self, c: NewChannel) -> Result<Channel, HostError> {
        let body = Obj::new()
            .set("kind", kind_out(&c.kind))
            .set("name", c.name)
            .set("encrypted", true)
            .opt("topic", c.topic)
            .opt("parent_id", c.parent_id)
            .opt("position", c.position)
            .opt("slowmode_s", c.slowmode_s)
            .opt(
                "overrides",
                c.overrides
                    .map(|list| Value::Array(list.into_iter().map(wire).collect())),
            );
        let answer = self.send("channel.create", None, &Value::from(body))?;
        Ok(channel(&answer))
    }

    fn delete(&mut self, channel_id: String) -> Result<(), HostError> {
        self.send("channel.delete", Some(&channel_id), &json!({}))
            .map(drop)
    }

    fn overrides(&mut self, channel_id: String) -> Result<Vec<PermissionOverride>, HostError> {
        let found = self
            .snapshot("channels")?
            .into_iter()
            .find(|c| c.get("channel_id").and_then(Value::as_str) == Some(&channel_id))
            .ok_or_else(|| host_error("NOT_FOUND", None))?;
        Ok(found.list_of("overrides").iter().filter_map(read).collect())
    }

    fn set_overrides(
        &mut self,
        channel_id: String,
        set: Vec<PermissionOverride>,
        remove: Vec<OverrideTarget>,
    ) -> Result<(), HostError> {
        let body = json!({
            "set": set.into_iter().map(wire).collect::<Vec<_>>(),
            "remove": remove.into_iter().map(target).collect::<Vec<_>>(),
        });
        self.send("channel.permissions.update", Some(&channel_id), &body)
            .map(drop)
    }
}
