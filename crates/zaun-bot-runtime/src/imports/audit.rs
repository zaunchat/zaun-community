//! `zaun:bot/audit` → `audit.list` (§8.8), with `target_id` from 1.1.0. The permission `VIEW_AUDIT_LOG` is the engine's
//! check, as for any member.

use crate::prelude::*;

use crate::bindings::zaun::bot::audit::{AuditQuery, Host};
use crate::bindings::zaun::bot::types::{AuditChange, AuditEntry};

/// A JSON value as the text WIT carries: a string as it is, anything else as JSON.
fn text(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}

/// One `audit.list` entry.
fn entry(v: &Value) -> AuditEntry {
    let target = v.get("target").unwrap_or(&Value::Null);
    let changes = v
        .get("changes")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|c| AuditChange {
                    field: c.str_of("field"),
                    old: c.get("old").unwrap_or(&Value::Null).to_string(),
                    new: c.get("new").unwrap_or(&Value::Null).to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    AuditEntry {
        audit_id: v.str_of("audit_id"),
        actor_id: v.opt_str("actor_id"),
        action: v.str_of("action"),
        target_kind: target.str_of("t"),
        target_id: target.get("c").filter(|c| !c.is_null()).map(text),
        at: v.u64_of("at"),
        reason: v.opt_str("reason"),
        changes,
    }
}

impl State {
    fn audit(&self, request: Obj) -> Result<Vec<AuditEntry>, HostError> {
        let answer = self.send("audit.list", None, &Value::from(request))?;
        Ok(answer.list_of("entries").iter().map(entry).collect())
    }
}

impl Host for State {
    fn list(
        &mut self,
        before: Option<String>,
        limit: u32,
        action: Option<String>,
        actor: Option<String>,
    ) -> Result<Vec<AuditEntry>, HostError> {
        self.audit(
            Obj::new()
                .set("limit", limit.clamp(1, 100))
                .opt("before", before)
                .opt("action", action)
                .opt("actor_id", actor),
        )
    }

    fn query(&mut self, q: AuditQuery) -> Result<Vec<AuditEntry>, HostError> {
        self.audit(
            Obj::new()
                .set("limit", q.limit.clamp(1, 100))
                .opt("before", q.before)
                .opt("action", q.action)
                .opt("actor_id", q.actor)
                .opt("target_id", q.target),
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_entry_keeps_ids_as_text_and_values_as_json() {
        let e = entry(
            &json!({"audit_id": "A", "actor_id": "M", "action": "member.ban",
            "target": {"t": "member", "c": "T"}, "at": 5, "reason": "spam",
            "changes": [{"field": "state", "old": "active", "new": "banned"}]}),
        );
        assert_eq!(
            (e.action.as_str(), e.target_kind.as_str()),
            ("member.ban", "member")
        );
        assert_eq!(e.target_id.as_deref(), Some("T"));
        assert_eq!(e.changes[0].new, "\"banned\"");
        let host = entry(
            &json!({"audit_id": "B", "actor_id": null, "action": "lockdown.expire",
            "target": {"t": "lockdown"}, "at": 1, "changes": []}),
        );
        assert!(host.actor_id.is_none() && host.target_id.is_none());
    }
}
