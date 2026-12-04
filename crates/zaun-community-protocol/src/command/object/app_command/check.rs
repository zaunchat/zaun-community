//! State-free rules of application commands (§8.14).

use std::collections::{BTreeMap, BTreeSet};

use super::{ApplicationCommand, ChoiceValue, CommandOption, CommandType, OptionType};
use crate::command::BodyError;
use crate::command::check::{self, JSON_SAFE_MAX};
use crate::limits::{
    APP_CHOICE_TEXT, APP_COMMAND_DESCRIPTION, APP_COMMAND_NAME, APP_COMMAND_OPTIONS,
    APP_COMMAND_TEXT_TOTAL, APP_COMMANDS, APP_LOCALIZATIONS, APP_OPTION_LENGTH_MAX,
};

/// A slash command or option name: Discord's `^[-_\p{Ll}\p{Lo}\p{N}]{1,32}$`.
///
/// SPEC: `\p{Lo}` (letters without case) is approximated as alphabetic and neither upper- nor
/// lower-case; Devanagari and Thai marks Discord also allows are not accepted.
fn slash_name(field: &str, name: &str) -> Result<(), BodyError> {
    check::text(field, name, APP_COMMAND_NAME)?;
    let ok = name.chars().all(|c| {
        c == '-'
            || c == '_'
            || c.is_numeric()
            || c.is_lowercase()
            || (c.is_alphabetic() && !c.is_uppercase())
    });
    if ok {
        Ok(())
    } else {
        Err(BodyError::bad(
            field,
            "must be lower case letters, digits, - or _",
        ))
    }
}

fn localizations(
    field: &str,
    map: &BTreeMap<String, String>,
    each: impl Fn(&str) -> Result<(), BodyError>,
) -> Result<usize, BodyError> {
    check::count(field, map.len(), APP_LOCALIZATIONS)?;
    let mut total = 0;
    for (tag, value) in map {
        if tag.is_empty()
            || tag.len() > 35
            || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(BodyError::bad(field, "a key is not a language tag"));
        }
        each(value)?;
        total += value.chars().count();
    }
    Ok(total)
}

/// Every command's rules, the per-type counts and unique names; at most 8 000 scalars of
/// text per command.
///
/// # Errors
/// The first violated rule.
pub fn check_commands(commands: &[ApplicationCommand]) -> Result<(), BodyError> {
    let (chat, user, message) = APP_COMMANDS;
    for (kind, max) in [
        (CommandType::ChatInput, chat),
        (CommandType::User, user),
        (CommandType::Message, message),
    ] {
        check::count(
            "commands",
            commands.iter().filter(|c| c.kind == kind).count(),
            max,
        )?;
    }
    let keys: Vec<(CommandType, &str)> =
        commands.iter().map(|c| (c.kind, c.name.as_str())).collect();
    check::unique("commands.name", &keys)?;
    commands.iter().try_for_each(command)
}

fn command(c: &ApplicationCommand) -> Result<(), BodyError> {
    let mut text = c.name.chars().count() + c.description.chars().count();
    if c.kind == CommandType::ChatInput {
        slash_name("commands.name", &c.name)?;
        check::text(
            "commands.description",
            &c.description,
            APP_COMMAND_DESCRIPTION,
        )?;
        text += localizations("commands.name_localizations", &c.name_localizations, |v| {
            slash_name("commands.name_localizations", v)
        })?;
        text += localizations(
            "commands.description_localizations",
            &c.description_localizations,
            |v| {
                check::text(
                    "commands.description_localizations",
                    v,
                    APP_COMMAND_DESCRIPTION,
                )
            },
        )?;
        text += options("commands.options", &c.options, 0)?;
    } else {
        check::text("commands.name", &c.name, APP_COMMAND_NAME)?;
        text += localizations("commands.name_localizations", &c.name_localizations, |v| {
            check::text("commands.name_localizations", v, APP_COMMAND_NAME)
        })?;
        if !c.description.is_empty()
            || !c.options.is_empty()
            || !c.description_localizations.is_empty()
        {
            return Err(BodyError::bad(
                "commands.description",
                "user and message commands have no description or options",
            ));
        }
    }
    if let Some(bits) = c.default_member_permissions {
        check::known_bits("commands.default_member_permissions", bits)?;
    }
    if text > APP_COMMAND_TEXT_TOTAL {
        return Err(BodyError::too_large("commands", APP_COMMAND_TEXT_TOTAL));
    }
    Ok(())
}

/// One list of options at `depth` (0: the command, 1: a group or subcommand, 2: a subcommand
/// in a group); returns the text it adds.
fn options(field: &str, list: &[CommandOption], depth: u8) -> Result<usize, BodyError> {
    check::count(field, list.len(), APP_COMMAND_OPTIONS)?;
    check::unique("commands.options.name", list.iter().map(|o| &o.name))?;
    let subs = list
        .iter()
        .filter(|o| matches!(o.kind, OptionType::SubCommand | OptionType::SubCommandGroup))
        .count();
    if subs != 0 && subs != list.len() {
        return Err(BodyError::bad(
            field,
            "subcommands cannot be mixed with other options",
        ));
    }
    let mut seen_optional = false;
    let mut text = 0;
    for o in list {
        if o.required && seen_optional {
            return Err(BodyError::bad(
                "commands.options.required",
                "required options come first",
            ));
        }
        seen_optional |= !o.required;
        text += option(o, depth)?;
    }
    Ok(text)
}

fn option(o: &CommandOption, depth: u8) -> Result<usize, BodyError> {
    use OptionType as T;
    slash_name("commands.options.name", &o.name)?;
    check::text(
        "commands.options.description",
        &o.description,
        APP_COMMAND_DESCRIPTION,
    )?;
    let mut text = o.name.chars().count() + o.description.chars().count();
    text += localizations(
        "commands.options.name_localizations",
        &o.name_localizations,
        |v| slash_name("commands.options.name_localizations", v),
    )?;
    text += localizations(
        "commands.options.description_localizations",
        &o.description_localizations,
        |v| {
            check::text(
                "commands.options.description_localizations",
                v,
                APP_COMMAND_DESCRIPTION,
            )
        },
    )?;
    let nested = match o.kind {
        T::SubCommandGroup if depth == 0 => true,
        T::SubCommand if depth <= 1 => true,
        T::SubCommand | T::SubCommandGroup => {
            return Err(BodyError::bad("commands.options.type", "nested too deep"));
        }
        _ => false,
    };
    if nested {
        if o.required {
            return Err(BodyError::bad(
                "commands.options.required",
                "not on a subcommand",
            ));
        }
        let inner = options("commands.options.options", &o.options, depth + 1)?;
        let groups_only_subs =
            o.kind != T::SubCommandGroup || o.options.iter().all(|c| c.kind == T::SubCommand);
        if !groups_only_subs {
            return Err(BodyError::bad(
                "commands.options.options",
                "a group holds subcommands",
            ));
        }
        return Ok(text + inner);
    }
    if !o.options.is_empty() {
        return Err(BodyError::bad(
            "commands.options.options",
            "only subcommands have options",
        ));
    }
    text += values(o)?;
    Ok(text)
}

/// Choices, bounds and the other per-type fields of a value option.
fn values(o: &CommandOption) -> Result<usize, BodyError> {
    use OptionType as T;
    let numeric = matches!(o.kind, T::Integer | T::Number);
    let choosable = numeric || o.kind == T::String;
    let bad = |f: &str, d: &str| Err(BodyError::bad(f, d.to_owned()));
    if !o.choices.is_empty() && (!choosable || o.autocomplete) {
        return bad(
            "commands.options.choices",
            "only on string, integer or number options without autocomplete",
        );
    }
    if o.autocomplete && !choosable {
        return bad(
            "commands.options.autocomplete",
            "only on string, integer or number options",
        );
    }
    if !o.channel_types.is_empty() && o.kind != T::Channel {
        return bad("commands.options.channel_types", "only on channel options");
    }
    if (o.min_value.is_some() || o.max_value.is_some()) && !numeric {
        return bad(
            "commands.options.min_value",
            "only on integer or number options",
        );
    }
    if (o.min_length.is_some() || o.max_length.is_some()) && o.kind != T::String {
        return bad("commands.options.min_length", "only on string options");
    }
    let lim = JSON_SAFE_MAX as f64;
    for v in [o.min_value, o.max_value].into_iter().flatten() {
        let integral = o.kind != T::Integer || v.fract() == 0.0;
        if !v.is_finite() || v.abs() > lim || !integral {
            return bad("commands.options.min_value", "out of range");
        }
    }
    if let (Some(lo), Some(hi)) = (o.min_value, o.max_value)
        && lo > hi
    {
        return bad("commands.options.min_value", "above max_value");
    }
    let max_len = o.max_length.unwrap_or(APP_OPTION_LENGTH_MAX);
    check::range(
        "commands.options.max_length",
        max_len,
        1,
        APP_OPTION_LENGTH_MAX,
    )?;
    check::range(
        "commands.options.min_length",
        o.min_length.unwrap_or(0),
        0,
        max_len,
    )?;
    check::count(
        "commands.options.choices",
        o.choices.len(),
        APP_COMMAND_OPTIONS,
    )?;
    let mut text = 0;
    let mut names = BTreeSet::new();
    for c in &o.choices {
        check::text("commands.options.choices.name", &c.name, APP_CHOICE_TEXT)?;
        if !names.insert(c.name.as_str()) {
            return bad("commands.options.choices.name", "contains a duplicate");
        }
        text += c.name.chars().count();
        match (&c.value, o.kind) {
            (ChoiceValue::String(s), T::String) => {
                check::text("commands.options.choices.value", s, APP_CHOICE_TEXT)?;
                text += s.chars().count();
            }
            (ChoiceValue::Number(n), T::Integer) if n.fract() == 0.0 && n.abs() <= lim => {}
            (ChoiceValue::Number(n), T::Number) if n.is_finite() && n.abs() <= lim => {}
            _ => {
                return bad(
                    "commands.options.choices.value",
                    "does not match the option type",
                );
            }
        }
    }
    Ok(text)
}
