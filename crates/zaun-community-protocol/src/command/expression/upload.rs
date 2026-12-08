//! `expression.upload` (§8.16): one piece of an image the member is about to create an
//! expression from. Pieces are keyed by the image's hash, so a client sends them all and the
//! `expression.create` behind them without waiting for any answer.

use crate::prelude::*;

use crate::expression::{STICKER_BYTES_MAX, UPLOAD_CHUNK_MAX};

/// `expression.upload`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    /// SHA3-256 of the whole image, base64url.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
    /// The whole image's size, bytes (1 to the sticker cap).
    pub size: u64,
    /// Where this piece starts: the bytes the host holds so far.
    pub offset: u64,
    /// The piece, base64url: 1 to 47 104 bytes.
    #[serde(with = "crate::b64::bytes")]
    pub data: Vec<u8>,
}

/// `expression.upload` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uploaded {
    /// The bytes the host now holds of this image.
    pub received: u64,
}

impl Validate for Upload {
    fn validate(&self) -> Result<(), BodyError> {
        self.check(STICKER_BYTES_MAX)
    }
}

impl Upload {
    /// The checks of a piece of an image of at most `max` bytes (a sticker's here, an
    /// avatar's for `member.avatar.upload`).
    pub(crate) fn check(&self, max: u64) -> Result<(), BodyError> {
        super::hash("sha3_256", &self.sha3_256)?;
        check::range("size", self.size, 1, max)?;
        if self.data.len() > UPLOAD_CHUNK_MAX {
            return Err(BodyError::too_large("data", UPLOAD_CHUNK_MAX));
        }
        if self.data.is_empty() {
            return Err(BodyError::bad("data", "is empty"));
        }
        if self.offset.saturating_add(self.data.len() as u64) > self.size {
            return Err(BodyError::bad("offset", "the piece ends past size"));
        }
        Ok(())
    }
}
