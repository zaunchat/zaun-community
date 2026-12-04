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

/// Largest integer a JSON number carries exactly (§2).
const JSON_SAFE_MAX: f64 = 9_007_199_254_740_991.0;

/// An integer option's value. The engine checks option numbers as `f64` and writes them back
/// that way (`7.0`), so a whole float within the exact range is the integer.
fn integer(n: &serde_json::Number) -> Option<i64> {
    n.as_i64().or_else(|| {
        let f = n
            .as_f64()
            .filter(|f| f.fract() == 0.0 && f.abs() <= JSON_SAFE_MAX)?;
        #[allow(clippy::cast_possible_truncation, reason = "whole and within ±2^53")]
        Some(f as i64)
    })
}

/// A filled-in option. A focused autocomplete value is partial text whatever the type; an
/// integer the engine would never pass (fractional, past ±2^53) arrives as a number rather
/// than a silent 0.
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
        (Some(Value::Number(n)), OptionKind::Integer) => match integer(n) {
            Some(i) => OptionValue::Integer(i),
            None => OptionValue::Number(n.as_f64().unwrap_or_default()),
        },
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

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zaun_community_protocol::command::object::{
        OptionType, OptionValue as Given, OptionValueKind,
    };

    use super::*;

    /// An option as the engine re-serialises it after validation (numbers are `f64`).
    fn engine_option(kind: OptionType, n: f64) -> Value {
        serde_json::to_value(Given {
            name: "n".to_owned(),
            kind,
            value: Some(OptionValueKind::Number(n)),
            options: Vec::new(),
            focused: false,
        })
        .unwrap_or_default()
    }

    #[test]
    fn integer_options_survive_the_engine() {
        let seven = engine_option(OptionType::Integer, 7.0);
        assert_eq!(seven["value"], json!(7.0), "the engine writes a float");
        assert!(matches!(received(&seven).value, OptionValue::Integer(7)));
        let big = engine_option(OptionType::Integer, -9_007_199_254_740_991.0);
        assert!(matches!(
            received(&big).value,
            OptionValue::Integer(-9_007_199_254_740_991)
        ));
        let plain = json!({"name": "n", "type": 4, "value": 3});
        assert!(matches!(received(&plain).value, OptionValue::Integer(3)));
        let half = engine_option(OptionType::Number, 0.5);
        assert!(
            matches!(received(&half).value, OptionValue::Number(n) if (n - 0.5).abs() < f64::EPSILON)
        );
    }
}
