//! Incoming interactions (`interaction.created`, §8.14).

use serde_json::Value;

use super::Read;
use super::in_message::message;
use super::in_objects::{attachment, channel, member, role};
use crate::bindings::zaun::bot::types::{
    CommandData, CommandKind, ComponentData, Interaction, InteractionData, ModalData, ModalValue,
    OptionKind, OptionValue, ReceivedOption, Resolved,
};

fn resolved(v: Option<&Value>) -> Resolved {
    let map = |key: &str| -> Vec<Value> {
        v.and_then(|r| r.get(key))
            .and_then(Value::as_object)
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    };
    Resolved {
        members: map("members").iter().map(member).collect(),
        roles: map("roles").iter().map(role).collect(),
        channels: map("channels").iter().map(channel).collect(),
        messages: map("messages")
            .iter()
            .map(|m| message(m, "", 0, 0))
            .collect(),
        attachments: map("attachments").iter().map(attachment).collect(),
    }
}

fn option_kind(n: u64) -> OptionKind {
    match n {
        4 => OptionKind::Integer,
        5 => OptionKind::Boolean,
        6 => OptionKind::User,
        7 => OptionKind::Channel,
        8 => OptionKind::Role,
        9 => OptionKind::Mentionable,
        10 => OptionKind::Number,
        11 => OptionKind::Attachment,
        _ => OptionKind::String,
    }
}

/// A filled-in option. A focused autocomplete value is partial text whatever the type.
fn received(o: &Value) -> ReceivedOption {
    let kind = option_kind(o.u64_of("type"));
    let value = match (o.get("value"), kind) {
        (Some(Value::String(s)), OptionKind::String) => OptionValue::Text(s.clone()),
        (
            Some(Value::String(s)),
            OptionKind::Integer | OptionKind::Number | OptionKind::Boolean,
        ) => OptionValue::Text(s.clone()),
        (Some(Value::String(s)), _) => OptionValue::Id(s.clone()),
        (Some(Value::Bool(b)), _) => OptionValue::Boolean(*b),
        (Some(Value::Number(n)), OptionKind::Integer) => {
            OptionValue::Integer(n.as_i64().unwrap_or_default())
        }
        (Some(Value::Number(n)), _) => OptionValue::Number(n.as_f64().unwrap_or_default()),
        _ => OptionValue::Text(String::new()),
    };
    ReceivedOption {
        name: o.str_of("name"),
        kind,
        value,
        focused: o.bool_of("focused"),
    }
}

/// Command data with the sub-command path flattened onto it.
fn command(d: &Value) -> CommandData {
    let mut options = d.list_of("options");
    let (mut group, mut sub) = (None, None);
    if let Some(first) = options.first().filter(|o| o.u64_of("type") == 2) {
        group = first.opt_str("name");
        options = first.list_of("options");
    }
    if let Some(first) = options.first().filter(|o| o.u64_of("type") == 1) {
        sub = first.opt_str("name");
        options = first.list_of("options");
    }
    let kind = match d.u64_of("type") {
        2 => CommandKind::User,
        3 => CommandKind::Message,
        _ => CommandKind::ChatInput,
    };
    CommandData {
        command_id: d.str_of("command_id"),
        name: d.str_of("name"),
        kind,
        group,
        sub_command: sub,
        options: options.iter().map(received).collect(),
        resolved: resolved(d.get("resolved")),
        target_id: d.opt_str("target_id"),
    }
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.list_of(key)
        .iter()
        .filter_map(|s| s.as_str().map(str::to_owned))
        .collect()
}

/// An interaction object as the host delivers it to the bot.
pub(crate) fn interaction(v: &Value) -> Interaction {
    let empty = Value::Null;
    let d = v.get("data").unwrap_or(&empty);
    let data = match v.u64_of("type") {
        3 => InteractionData::Component(ComponentData {
            custom_id: d.str_of("custom_id"),
            component_type: u8::try_from(d.u64_of("component_type")).unwrap_or_default(),
            values: strings(d, "values"),
            resolved: resolved(d.get("resolved")),
        }),
        4 => InteractionData::Autocomplete(command(d)),
        5 => InteractionData::ModalSubmit(ModalData {
            custom_id: d.str_of("custom_id"),
            components: d
                .list_of("components")
                .iter()
                .map(|c| ModalValue {
                    id: c.opt_u64("id").and_then(|n| u32::try_from(n).ok()),
                    custom_id: c.str_of("custom_id"),
                    component_type: u8::try_from(c.u64_of("type")).unwrap_or_default(),
                    value: c.opt_str("value"),
                    values: strings(c, "values"),
                })
                .collect(),
            resolved: resolved(d.get("resolved")),
        }),
        _ => InteractionData::Command(command(d)),
    };
    let channel_id = v.str_of("channel_id");
    Interaction {
        interaction_id: v.str_of("interaction_id"),
        bot_id: v.str_of("bot_id"),
        member: member(v.get("member").unwrap_or(&empty)),
        app_permissions: v.u64_of("app_permissions"),
        locale: v.opt_str("locale"),
        message: v.get("message").map(|m| message(m, &channel_id, 0, 0)),
        data,
        created_at: v.u64_of("created_at"),
        channel_id,
    }
}

/// Whether the interaction JSON is a component click (auto-defer uses `DEFERRED_UPDATE`).
pub(crate) fn is_component(v: &Value) -> bool {
    v.u64_of("type") == 3
}
