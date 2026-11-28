//! Field helpers for staged envelope parsing.

use std::fmt;
use std::marker::PhantomData;

use serde::de::value::MapAccessDeserializer;
use serde::de::{DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

use super::ErrorBody;

/// Deserializes `T` from a JSON **object** only. Derived struct impls also accept a JSON array
/// (fields by position), which an envelope must never be. Values still go through the
/// original deserializer, so `RawValue` fields keep their exact text.
pub(super) fn object_only<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON object")
        }
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object(PhantomData))
}

/// `deserialize_with` for a field that MUST be present but may be `null` (`request_id`):
/// without `default`, serde reports a missing field instead of yielding `None`.
pub(super) fn nullable<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}

/// `deserialize_with` + `default` for staged parsing: `None` when absent, the raw text when
/// present (including a literal `null`).
pub(super) fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<&'de RawValue>, D::Error> {
    <&'de RawValue>::deserialize(d).map(Some)
}

/// Whether a raw value is the literal `null`.
pub(super) fn is_null(raw: &RawValue) -> bool {
    raw.get() == "null"
}

/// Parses one field, mapping any failure to `BAD_REQUEST{field}` without echoing the value.
pub(super) fn field<T: DeserializeOwned>(raw: &RawValue, name: &str) -> Result<T, ErrorBody> {
    serde_json::from_str(raw.get()).map_err(|_| ErrorBody::bad_request(Some(name)))
}

/// Parses an optional field: absent or `null` → `None`.
pub(super) fn optional<T: DeserializeOwned>(
    raw: Option<&RawValue>,
    name: &str,
) -> Result<Option<T>, ErrorBody> {
    match raw {
        Some(r) if !is_null(r) => field(r, name).map(Some),
        _ => Ok(None),
    }
}

/// A required `body`: present and a JSON object; returned as received for hashing (§7.3).
pub(super) fn body_object(raw: Option<&RawValue>) -> Result<Box<RawValue>, ErrorBody> {
    match raw {
        Some(r) if r.get().starts_with('{') => Ok(r.to_owned()),
        _ => Err(ErrorBody::bad_request(Some("body"))),
    }
}
