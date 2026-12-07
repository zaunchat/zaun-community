//! `expression.fetch` (§8.16): images by hash, inline. One answer carries up to
//! [`FETCH_BYTES`](crate::expression::FETCH_BYTES) of image bytes: whole small images, then a first piece of the next; the
//! client asks for the rest with `offset`. Read-only, so it is never idempotency-recorded.

use crate::prelude::*;

use crate::expression::FETCH_HASHES;

/// `expression.fetch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetch {
    /// SHA3-256 of each image wanted, base64url; 1–32, distinct.
    #[serde(with = "hashes")]
    pub hashes: Vec<Vec<u8>>,
    /// With exactly one hash: the byte to start at (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

/// One image, or a piece of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchedPart {
    /// Its SHA3-256, base64url.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
    /// The whole image's size.
    pub size: u64,
    /// Where `data` starts.
    pub offset: u64,
    /// The bytes, base64url; the image is whole once `offset + data` reaches `size`.
    #[serde(with = "crate::b64::bytes")]
    pub data: Vec<u8>,
}

/// `expression.fetch` response: the wanted images in order while they fit, at least a piece
/// of the first; `missing` names the hashes no expression of this community has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetched {
    /// Images and pieces, in the order asked.
    pub parts: Vec<FetchedPart>,
    /// Hashes of no live expression here.
    #[serde(with = "hashes")]
    pub missing: Vec<Vec<u8>>,
    /// Images over [`INLINE_MAX`](crate::expression::INLINE_MAX): the host sends each as a
    /// SimpleX file captioned [`image_caption`](crate::expression::image_caption) right after
    /// this answer.
    #[serde(default, with = "hashes", skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Vec<u8>>,
}

impl Validate for Fetch {
    fn validate(&self) -> Result<(), BodyError> {
        if self.hashes.is_empty() {
            return Err(BodyError::bad("hashes", "is empty"));
        }
        check::count("hashes", self.hashes.len(), FETCH_HASHES)?;
        for h in &self.hashes {
            super::hash("hashes", h)?;
        }
        check::unique("hashes", &self.hashes)?;
        if self.offset.is_some() && self.hashes.len() != 1 {
            return Err(BodyError::bad("offset", "only with one hash"));
        }
        Ok(())
    }
}

/// A list of base64url byte strings.
mod hashes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(v: &[Vec<u8>], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter().map(|b| crate::b64::encode(b)))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<u8>>, D::Error> {
        Vec::<String>::deserialize(d)?
            .iter()
            .map(|t| crate::b64::decode(t).map_err(serde::de::Error::custom))
            .collect()
    }
}
