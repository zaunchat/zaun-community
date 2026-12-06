//! [`PageCursor`]: the opaque position of a snapshot page.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A snapshot page cursor: a 16-byte role or channel id (§10.1 `after?: id`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageCursor(pub [u8; 16]);

impl fmt::Debug for PageCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PageCursor({})", crate::b64::encode(&self.0))
    }
}

impl Serialize for PageCursor {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::b64::encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for PageCursor {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        crate::b64::decode_array(&text)
            .map(Self)
            .map_err(|_| serde::de::Error::custom("invalid id"))
    }
}
