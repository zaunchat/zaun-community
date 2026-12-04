//! JSON conventions shared by every module (specification §2, §3.6, §7).

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// `#[serde(with = "crate::json::u64_decimal")]`: a `u64` as a JSON decimal string, because
/// JavaScript numbers lose bits above 2^53 (permission sets, ADR-0006).
///
/// Decoding accepts only canonical decimals: ASCII digits, no sign, no leading zeros (except
/// `"0"`), no whitespace, at most `u64::MAX`.
pub mod u64_decimal {
    use super::{Deserialize, Deserializer, Serializer};
    use serde::de::Error as _;

    /// Serializes as a decimal string.
    ///
    /// # Errors
    /// Only the serializer's own errors.
    pub fn serialize<S: Serializer>(value: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&value.to_string())
    }

    /// Deserializes a canonical decimal string.
    ///
    /// # Errors
    /// A number, a non-canonical decimal or an overflow.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        parse(&text).ok_or_else(|| D::Error::custom("expected a canonical decimal string"))
    }

    /// Parses a canonical decimal.
    #[must_use]
    pub fn parse(text: &str) -> Option<u64> {
        let canonical = !text.is_empty()
            && text.bytes().all(|b| b.is_ascii_digit())
            && (text == "0" || !text.starts_with('0'));
        if canonical { text.parse().ok() } else { None }
    }
}

/// A signed object as it travels in JSON (specification §3.6): the canonical bytes `B` and the
/// composite signature, both base64url. Receivers verify `sig` over `bytes` with the context of
/// the object type they expect before decoding `bytes`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedJson {
    /// Canonical encoding `B` of the object (specification §3.1, §4).
    #[serde(with = "crate::b64::bytes")]
    pub bytes: Vec<u8>,
    /// Encoded `Signature` (specification §3.4).
    #[serde(with = "crate::b64::bytes")]
    pub sig: Vec<u8>,
}

impl std::fmt::Debug for SignedJson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignedJson")
            .field("bytes_len", &self.bytes.len())
            .field("sig_len", &self.sig.len())
            .finish()
    }
}

/// A field that distinguishes "absent" from "null" in update commands
/// (`channel.update` with `"topic": null` clears the topic; no `topic` leaves it).
///
/// Use with `#[serde(default, skip_serializing_if = "Patch::is_keep")]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Patch<T> {
    /// The field was absent: keep the current value.
    #[default]
    Keep,
    /// The field was `null`: clear it.
    Clear,
    /// The field was present: set it.
    Set(T),
}

impl<T> Patch<T> {
    /// Whether the field was absent.
    #[must_use]
    pub const fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

impl<T: Serialize> Serialize for Patch<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Keep | Self::Clear => s.serialize_none(),
            Self::Set(value) => value.serialize(s),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(d)
            .map(|value| value.map_or(Self::Clear, Self::Set))
            .map_err(|e| D::Error::custom(e.to_string()))
    }
}

/// `skip_serializing_if` for a `u32` that is absent when 0 (message `flags`, §8.14).
#[must_use]
#[allow(clippy::trivially_copy_pass_by_ref)]
pub const fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Bits {
        #[serde(with = "u64_decimal")]
        allow: u64,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Update {
        #[serde(default, skip_serializing_if = "Patch::is_keep")]
        topic: Patch<String>,
    }

    #[test]
    fn u64_is_a_canonical_decimal_string() {
        let json = serde_json::to_string(&Bits { allow: u64::MAX }).unwrap();
        assert_eq!(json, r#"{"allow":"18446744073709551615"}"#);
        assert_eq!(serde_json::from_str::<Bits>(&json).unwrap().allow, u64::MAX);
        for bad in [
            r#"{"allow":1}"#,
            r#"{"allow":"01"}"#,
            r#"{"allow":"+1"}"#,
            r#"{"allow":" 1"}"#,
            r#"{"allow":""}"#,
            r#"{"allow":"18446744073709551616"}"#,
        ] {
            assert!(serde_json::from_str::<Bits>(bad).is_err(), "{bad}");
        }
        assert_eq!(
            serde_json::from_str::<Bits>(r#"{"allow":"0"}"#)
                .unwrap()
                .allow,
            0
        );
    }

    #[test]
    fn patch_distinguishes_absent_null_and_value() {
        assert_eq!(
            serde_json::from_str::<Update>("{}").unwrap().topic,
            Patch::Keep
        );
        assert_eq!(
            serde_json::from_str::<Update>(r#"{"topic":null}"#)
                .unwrap()
                .topic,
            Patch::Clear
        );
        assert_eq!(
            serde_json::from_str::<Update>(r#"{"topic":"x"}"#)
                .unwrap()
                .topic,
            Patch::Set("x".into())
        );
        assert_eq!(
            serde_json::to_string(&Update { topic: Patch::Keep }).unwrap(),
            "{}"
        );
    }
}
