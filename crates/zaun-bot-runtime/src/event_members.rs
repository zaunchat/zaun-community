//! zaun:bot 1.2.0's `event-members` export (world `bot-sdk`): the members an event names, as the
//! engine put them in a bot's copy of the envelope (`body.members`: a message's author, a
//! reaction's member). A bot that exports it gets each event through it; one that does not
//! (every bot before 1.2.0) through the world's `on-event`, as before.

use wasmtime::Store;
use wasmtime::component::{ComponentType, Instance, Lower, TypedFunc};

use crate::bindings::zaun::bot::types::Event;
use crate::prelude::*;

/// The export's instance name; wasmtime finds a bot's `@1.n` export under it by semver.
/// The export's names, newest first: a bot built against a later 1.x exports the same
/// interface under its own version.
const EXPORTS: [&str; 2] = [
    "zaun:bot/event-members@1.3.0",
    "zaun:bot/event-members@1.2.0",
];

/// `event-members.member-summary`.
#[derive(ComponentType, Lower, Clone, Debug, PartialEq, Eq)]
#[component(record)]
pub(crate) struct MemberSummary {
    #[component(name = "member-id")]
    pub(crate) member_id: String,
    #[component(name = "bot-id")]
    pub(crate) bot_id: Option<String>,
    #[component(name = "display-name")]
    pub(crate) display_name: String,
    #[component(name = "role-ids")]
    pub(crate) role_ids: Vec<String>,
}

/// `event-members.on-event`.
pub(crate) type OnEvent = TypedFunc<(Event, Vec<MemberSummary>), ()>;

/// The bot's `event-members.on-event`, when it exports one.
pub(crate) fn lookup(store: &mut Store<State>, instance: &Instance) -> Option<OnEvent> {
    let iface = EXPORTS
        .iter()
        .find_map(|name| instance.get_export_index(&mut *store, None, name))?;
    let func = instance.get_export_index(&mut *store, Some(&iface), "on-event")?;
    instance.get_typed_func(&mut *store, func).ok()
}

/// The members an envelope's body names (`members`, for bots only); none when absent.
pub(crate) fn of(v: &Value) -> Vec<MemberSummary> {
    let list = v
        .get("body")
        .and_then(|b| b.get("members"))
        .and_then(Value::as_array);
    list.map_or_else(Vec::new, |l| {
        l.iter()
            .map(|m| MemberSummary {
                member_id: m.str_of("member_id"),
                bot_id: m.opt_str("bot_id"),
                display_name: m.str_of("display_name"),
                role_ids: crate::convert::inbound::objects::ids(m, "role_ids"),
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn members_come_from_the_body() {
        let v = json!({"type": "message.created", "body": {"author_id": "A", "members": [
            {"member_id": "A", "bot_id": "B", "display_name": "Ann", "role_ids": ["R1"]},
            {"member_id": "C", "display_name": "Cy", "role_ids": []}]}});
        let got = of(&v);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].bot_id.as_deref(), Some("B"));
        assert_eq!(got[0].role_ids, ["R1"]);
        assert_eq!(got[1].bot_id, None);
        assert!(of(&json!({"type": "message.created", "body": {}})).is_empty());
    }
}
