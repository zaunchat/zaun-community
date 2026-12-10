//! `zaun:bot/roles` (1.1.0) → `role.create`, `role.update`, `role.delete` and `role.reorder`
//! on the bot's connection, so the engine checks `MANAGE_ROLES`, the hierarchy, the bits the
//! bot holds (H3) and `MANAGE_BOTS` (H6) as for any member (specification §8.4).

use crate::prelude::*;

use crate::bindings::zaun::bot::roles::{Host, NewRole, RoleEdit, RolePosition};
use crate::bindings::zaun::bot::types::Role;
use crate::convert::inbound::objects::role;

/// `some(none)` as JSON `null`, `some(some(v))` as `v`.
pub(crate) fn patch<T: Into<Value>>(o: Obj, key: &str, v: Option<Option<T>>) -> Obj {
    match v {
        Some(Some(v)) => o.set(key, v),
        Some(None) => o.set(key, Value::Null),
        None => o,
    }
}

impl Host for State {
    fn create(&mut self, r: NewRole) -> Result<Role, HostError> {
        let body = Obj::new()
            .set("name", r.name)
            .opt("color", r.color)
            .set("hoist", r.hoist)
            .set("mentionable", r.mentionable)
            .set("permissions", r.permissions.to_string());
        let answer = self.send("role.create", None, &Value::from(body))?;
        Ok(role(&answer))
    }

    fn edit(&mut self, role_id: String, e: RoleEdit) -> Result<Role, HostError> {
        let body = Obj::new()
            .set("role_id", role_id)
            .opt("name", e.name)
            .opt("hoist", e.hoist)
            .opt("mentionable", e.mentionable)
            .opt("permissions", e.permissions.map(|p| p.to_string()));
        let body = patch(body, "color", e.color);
        let answer = self.send("role.update", None, &Value::from(body))?;
        Ok(role(&answer))
    }

    fn delete(&mut self, role_id: String) -> Result<(), HostError> {
        self.send("role.delete", None, &json!({ "role_id": role_id }))
            .map(drop)
    }

    fn reorder(&mut self, positions: Vec<RolePosition>) -> Result<(), HostError> {
        let positions: Vec<Value> = positions
            .into_iter()
            .map(|p| json!({ "role_id": p.role_id, "position": p.position }))
            .collect();
        self.send("role.reorder", None, &json!({ "positions": positions }))
            .map(drop)
    }
}
