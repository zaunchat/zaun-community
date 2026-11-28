//! Decoding bodies with field blame, and serde helpers for nullable and optional byte
//! fields.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use crate::command::BodyError;

/// Decodes a body object, blaming the top-level field at fault on error.
///
/// Only a JSON object is a body: serde would otherwise accept an array for a struct.
pub(crate) fn decode<T: DeserializeOwned>(body: &str) -> Result<T, BodyError> {
    if !body
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .starts_with('{')
    {
        return Err(BodyError::BadRequest {
            field: None,
            detail: "the body must be a JSON object".into(),
        });
    }
    serde_json::from_str(body).map_err(|e| BodyError::BadRequest {
        field: blame(body, &e),
        detail: e.to_string(),
    })
}

/// The top-level key whose value contains the error position, else the field a "missing" or
/// "duplicate" error names.
///
/// serde_json reports a type error just after the offending token, so a value's span includes
/// the position after it; a top-level "missing field" error sits on the closing brace, just
/// after the last value, so for those only the strict interior counts.
fn blame(body: &str, err: &serde_json::Error) -> Option<String> {
    let text = err.to_string();
    let missing = text.starts_with("missing field `");
    let offset = byte_offset(body, err.line(), err.column());
    if let (Some(offset), Ok(fields)) = (
        offset,
        serde_json::from_str::<HashMap<String, &RawValue>>(body),
    ) {
        let base = body.as_ptr() as usize;
        for (key, raw) in fields {
            let start = (raw.get().as_ptr() as usize).saturating_sub(base);
            let end = start + raw.get().len();
            let inside = if missing {
                start < offset && offset < end
            } else {
                (start..=end).contains(&offset)
            };
            if inside {
                return Some(key);
            }
        }
    }
    ["missing field `", "duplicate field `"]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .and_then(|rest| rest.split('`').next())
        .map(str::to_owned)
}

/// serde_json reports a 1-based line and a byte column.
fn byte_offset(body: &str, line: usize, column: usize) -> Option<usize> {
    let before: usize = body
        .split('\n')
        .take(line.checked_sub(1)?)
        .map(|l| l.len() + 1)
        .sum();
    Some(before + column.saturating_sub(1))
}

/// `#[serde(deserialize_with = "crate::command::check::nullable::deserialize")]` on an
/// `Option<T>`: the field is **required** but may be `null` (the spec writes `x: T | null`
/// without `?`). Without `deserialize_with`, serde would treat a missing field as `null`.
pub(crate) mod nullable {
    use serde::{Deserialize, Deserializer};

    /// Deserializes `T` or `null`.
    pub(crate) fn deserialize<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Option::<T>::deserialize(d)
    }
}

/// `Option<Vec<u8>>` as optional base64url.
pub(crate) mod opt_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(
        value: &Option<Vec<u8>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(bytes) => crate::b64::bytes::serialize(bytes, s),
            None => s.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Vec<u8>>, D::Error> {
        #[derive(Deserialize)]
        struct Wrap(#[serde(with = "crate::b64::bytes")] Vec<u8>);
        Ok(Option::<Wrap>::deserialize(d)?.map(|Wrap(bytes)| bytes))
    }
}
