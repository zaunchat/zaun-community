//! One option value against its definition (§8.14).

use zaun_community_protocol::command::object::{
    ChoiceValue, CommandOption, OptionType, OptionValue, OptionValueKind,
};
use zaun_community_protocol::envelope::ErrorBody;

use crate::service::interactions::entities::Lookup;
use crate::service::{ChannelView, ServiceError};

const FIELD: &str = "options.value";
/// Largest integer a JSON number carries exactly (§2).
const JSON_SAFE_MAX: u64 = (1 << 53) - 1;

fn bad() -> ServiceError {
    ErrorBody::bad_request(Some(FIELD)).into()
}

/// A number within the option's bounds and choices.
fn number(def: &CommandOption, n: f64) -> Result<(), ServiceError> {
    #[allow(clippy::cast_precision_loss)]
    let lim = JSON_SAFE_MAX as f64;
    let integral = def.kind != OptionType::Integer || n.fract() == 0.0;
    let within = def.min_value.is_none_or(|lo| n >= lo) && def.max_value.is_none_or(|hi| n <= hi);
    let chosen = def.choices.is_empty()
        || def
            .choices
            .iter()
            .any(|c| matches!(c.value, ChoiceValue::Number(v) if (v - n).abs() < f64::EPSILON));
    if n.is_finite() && n.abs() <= lim && integral && within && chosen {
        Ok(())
    } else {
        Err(bad())
    }
}

/// A string within the option's lengths and choices.
fn string(def: &CommandOption, s: &str) -> Result<(), ServiceError> {
    let len = u32::try_from(s.chars().count()).unwrap_or(u32::MAX);
    let within =
        def.min_length.is_none_or(|lo| len >= lo) && def.max_length.is_none_or(|hi| len <= hi);
    let chosen = def.choices.is_empty()
        || def
            .choices
            .iter()
            .any(|c| matches!(&c.value, ChoiceValue::String(v) if v == s));
    if within && chosen { Ok(()) } else { Err(bad()) }
}

/// Checks `given` against `def` and resolves the entity it names.
pub(crate) fn check(
    lookup: &mut Lookup<'_, '_>,
    view: &ChannelView,
    def: &CommandOption,
    given: &OptionValue,
) -> Result<(), ServiceError> {
    use OptionType as T;
    use OptionValueKind as V;
    let Some(value) = &given.value else {
        return Err(bad());
    };
    match (def.kind, value) {
        (T::String, V::String(s)) => string(def, s),
        (T::Integer | T::Number, V::Number(n)) => number(def, *n),
        (T::Boolean, V::Bool(_)) => Ok(()),
        (T::User, V::String(s)) => lookup.member(s, FIELD).map(|_| ()),
        (T::Role, V::String(s)) => lookup.role(s, FIELD).map(|_| ()),
        (T::Mentionable, V::String(s)) => lookup.mentionable(s, FIELD),
        (T::Channel, V::String(s)) => lookup.channel(s, &def.channel_types, FIELD).map(|_| ()),
        (T::Attachment, V::String(s)) => lookup.attachment(s, view, FIELD).map(|_| ()),
        _ => Err(bad()),
    }
}
