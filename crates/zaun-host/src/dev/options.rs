//! A slash command's arguments as typed (`/roll sides:20 loud`), turned into the option values
//! of `interaction.create` against the command's definition.

use zaun_community_protocol::command::object::{
    ChoiceValue, CommandOption, OptionType, OptionValue, OptionValueKind,
};

/// Splits `args` into words; `"…"` or `'…'` keeps spaces in one word.
#[must_use]
pub fn words(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    for c in args.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// The option values `args` gives a command with options `defs`. A word `name:value` (or
/// `name=value`) sets that option; other words fill the remaining options in order, the last
/// text option taking the rest of the line; a first word naming a subcommand (or group)
/// selects it. `resolve` turns a user, channel, role or mentionable word into an id.
///
/// # Errors
/// Why the words do not fit the command (an unknown option, a bad number, a missing
/// required option).
pub fn options(
    defs: &[CommandOption],
    args: &[String],
    resolve: &dyn Fn(OptionType, &str) -> Option<String>,
) -> Result<Vec<OptionValue>, String> {
    let sub = |t| matches!(t, OptionType::SubCommand | OptionType::SubCommandGroup);
    if let Some(first) = args.first()
        && let Some(def) = defs.iter().find(|d| sub(d.kind) && d.name == *first)
    {
        return Ok(vec![OptionValue {
            name: def.name.clone(),
            kind: def.kind,
            value: None,
            options: options(&def.options, &args[1..], resolve)?,
            focused: false,
        }]);
    }
    if defs.iter().any(|d| sub(d.kind)) {
        let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        return Err(format!("choose a subcommand: {}", names.join(", ")));
    }
    let mut given: Vec<(usize, String)> = Vec::new();
    let mut positional = Vec::new();
    for word in args {
        let named = word.split_once([':', '=']).and_then(|(n, v)| {
            let i = defs.iter().position(|d| d.name == n)?;
            Some((i, v.to_owned()))
        });
        match named {
            Some(n) => given.push(n),
            None => positional.push(word.clone()),
        }
    }
    let free: Vec<usize> = (0..defs.len())
        .filter(|i| given.iter().all(|(g, _)| g != i))
        .collect();
    let mut free = free.into_iter();
    let mut rest = positional.into_iter().peekable();
    while let Some(word) = rest.next() {
        let Some(i) = free.next() else {
            return Err(format!("too many arguments at {word:?}"));
        };
        let last_text = defs[i].kind == OptionType::String
            && defs[i + 1..].iter().all(|d| d.kind != OptionType::String);
        let mut value = word;
        if last_text {
            for more in rest.by_ref() {
                value.push(' ');
                value.push_str(&more);
            }
        }
        given.push((i, value));
    }
    for d in defs.iter().enumerate().filter(|(_, d)| d.required) {
        if given.iter().all(|(g, _)| *g != d.0) {
            return Err(format!("missing required option {}", d.1.name));
        }
    }
    given.sort_by_key(|(i, _)| *i);
    given
        .into_iter()
        .map(|(i, v)| value(&defs[i], &v, resolve))
        .collect()
}

fn value(
    def: &CommandOption,
    word: &str,
    resolve: &dyn Fn(OptionType, &str) -> Option<String>,
) -> Result<OptionValue, String> {
    let bad = |what: &str| format!("{}: {word:?} is not {what}", def.name);
    // A choice may be given by its name.
    let chosen = def
        .choices
        .iter()
        .find(|c| c.name == word)
        .map(|c| &c.value);
    let word = &match chosen {
        Some(ChoiceValue::String(s)) => s.clone(),
        Some(ChoiceValue::Number(n)) => n.to_string(),
        None => word.to_owned(),
    };
    let v = match def.kind {
        OptionType::Integer => {
            let n: i64 = word.parse().map_err(|_| bad("an integer"))?;
            #[allow(clippy::cast_precision_loss, reason = "|x| < 2^53 on the wire")]
            OptionValueKind::Number(n as f64)
        }
        OptionType::Number => OptionValueKind::Number(word.parse().map_err(|_| bad("a number"))?),
        OptionType::Boolean => match word.as_str() {
            "true" | "yes" | "on" | "1" => OptionValueKind::Bool(true),
            "false" | "no" | "off" | "0" => OptionValueKind::Bool(false),
            _ => return Err(bad("true or false")),
        },
        OptionType::User | OptionType::Channel | OptionType::Role | OptionType::Mentionable => {
            OptionValueKind::String(resolve(def.kind, word).unwrap_or_else(|| word.to_owned()))
        }
        _ => OptionValueKind::String(word.to_owned()),
    };
    Ok(OptionValue {
        name: def.name.clone(),
        kind: def.kind,
        value: Some(v),
        options: Vec::new(),
        focused: false,
    })
}
