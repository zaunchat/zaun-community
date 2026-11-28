//! Field helpers shared by the signed objects: rule checks that run on both encode and decode.

use crate::encoding::{DecodeError, EncodeError, Reader, Writer};
use crate::limits::text_within;

/// A field rule that failed, by field name.
pub(super) type Rule = Result<(), &'static str>;

/// Fails with `field` unless `ok`.
pub(super) const fn ensure(ok: bool, field: &'static str) -> Rule {
    if ok { Ok(()) } else { Err(field) }
}

/// Runs the object's rules before encoding.
pub(super) fn encode_checked(rules: Rule) -> Result<(), EncodeError> {
    rules.map_err(EncodeError::Invalid)
}

/// Runs the object's rules after decoding.
pub(super) fn decode_checked<T>(
    value: T,
    rules: impl FnOnce(&T) -> Rule,
) -> Result<T, DecodeError> {
    rules(&value).map_err(DecodeError::Invalid)?;
    Ok(value)
}

/// The byte ceiling of a text field limited to `max` scalars (`limits.rs`: 4× the scalars).
pub(super) const fn text_bytes(max_scalars: usize) -> usize {
    max_scalars * 4
}

/// A human-text field: `min..=max` scalars and at most 4×`max` bytes.
pub(super) fn text_rule(text: &str, range: (usize, usize), field: &'static str) -> Rule {
    ensure(text_within(text, range), field)
}

/// An optional human-text field.
pub(super) fn opt_text_rule(text: Option<&String>, max: usize, field: &'static str) -> Rule {
    text.map_or(Ok(()), |text| text_rule(text, (0, max), field))
}

/// Writes `option<string>`.
pub(super) fn put_opt_string(
    w: &mut Writer,
    text: Option<&String>,
    max: usize,
) -> Result<(), EncodeError> {
    w.option(text, |w, text| w.string(text, max))
}

/// Reads `option<string>`.
pub(super) fn get_opt_string(
    r: &mut Reader<'_>,
    max: usize,
) -> Result<Option<String>, DecodeError> {
    r.option(|r| r.string(max).map(str::to_owned))
}

/// Writes `list<string>`.
pub(super) fn put_strings(
    w: &mut Writer,
    items: &[String],
    count: usize,
    max: usize,
) -> Result<(), EncodeError> {
    w.list(items, count, |w, item| w.string(item, max))
}

/// Reads `list<string>`.
pub(super) fn get_strings(
    r: &mut Reader<'_>,
    count: usize,
    max: usize,
) -> Result<Vec<String>, DecodeError> {
    r.list(count, |r| r.string(max).map(str::to_owned))
}
