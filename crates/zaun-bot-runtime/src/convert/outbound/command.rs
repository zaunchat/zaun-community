//! Outgoing application commands (`command.set`, §8.14).

use crate::prelude::*;

use serde_json::Map;

use crate::bindings::zaun::bot::types::{
    ApplicationCommand, Choice, ChoiceValue, CommandEntry, CommandKind, CommandOption, Localized,
    OptionKind, SubCommand,
};
use crate::convert::kind_out;

pub(crate) const fn command_kind(k: CommandKind) -> u8 {
    match k {
        CommandKind::ChatInput => 1,
        CommandKind::User => 2,
        CommandKind::Message => 3,
    }
}

pub(crate) const fn option_kind(k: OptionKind) -> u8 {
    match k {
        OptionKind::String => 3,
        OptionKind::Integer => 4,
        OptionKind::Boolean => 5,
        OptionKind::User => 6,
        OptionKind::Channel => 7,
        OptionKind::Role => 8,
        OptionKind::Mentionable => 9,
        OptionKind::Number => 10,
        OptionKind::Attachment => 11,
    }
}

fn localized(list: &[Localized]) -> Option<Value> {
    if list.is_empty() {
        return None;
    }
    let map: Map<String, Value> = list
        .iter()
        .map(|l| (l.locale.clone(), Value::from(l.text.clone())))
        .collect();
    Some(Value::Object(map))
}

fn named(
    kind: u8,
    name: &str,
    names: &[Localized],
    description: &str,
    descriptions: &[Localized],
) -> Obj {
    Obj::new()
        .set("type", kind)
        .set("name", name)
        .opt("name_localizations", localized(names))
        .set("description", description)
        .opt("description_localizations", localized(descriptions))
}

/// A choice: of an option, or an autocomplete result.
pub(crate) fn choice(c: &Choice) -> Value {
    let value = match &c.value {
        ChoiceValue::Text(s) => Value::from(s.clone()),
        ChoiceValue::Integer(i) => Value::from(*i),
        ChoiceValue::Number(n) => Value::from(*n),
    };
    Obj::new()
        .set("name", c.name.clone())
        .opt("name_localizations", localized(&c.name_localizations))
        .set("value", value)
        .into()
}

fn value_option(o: &CommandOption) -> Value {
    let choices = o.choices.iter().map(choice).collect();
    named(
        option_kind(o.kind),
        &o.name,
        &o.name_localizations,
        &o.description,
        &o.description_localizations,
    )
    .flag("required", o.required)
    .list("choices", choices)
    .list(
        "channel_types",
        o.channel_types.iter().map(|k| kind_out(k)).collect(),
    )
    .opt("min_value", o.min_value)
    .opt("max_value", o.max_value)
    .opt("min_length", o.min_length)
    .opt("max_length", o.max_length)
    .flag("autocomplete", o.autocomplete)
    .into()
}

fn sub(s: &SubCommand) -> Value {
    named(
        1,
        &s.name,
        &s.name_localizations,
        &s.description,
        &s.description_localizations,
    )
    .list("options", s.options.iter().map(value_option).collect())
    .into()
}

fn entry(e: &CommandEntry) -> Value {
    match e {
        CommandEntry::ValueOption(o) => value_option(o),
        CommandEntry::SubCommand(s) => sub(s),
        CommandEntry::Group(g) => named(
            2,
            &g.name,
            &g.name_localizations,
            &g.description,
            &g.description_localizations,
        )
        .list("options", g.sub_commands.iter().map(sub).collect())
        .into(),
    }
}

/// One command of `command.set`. The permission bits are a decimal string (§2).
pub(crate) fn command(c: &ApplicationCommand) -> Value {
    named(
        command_kind(c.kind),
        &c.name,
        &c.name_localizations,
        &c.description,
        &c.description_localizations,
    )
    .list("options", c.options.iter().map(entry).collect())
    .opt(
        "default_member_permissions",
        c.default_member_permissions.map(|p| p.to_string()),
    )
    .into()
}
