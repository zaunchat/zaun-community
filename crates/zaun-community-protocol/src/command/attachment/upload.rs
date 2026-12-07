//! `attachment.upload`: a relay-only upload with its sender description, or a kept one whose
//! bytes follow as a SimpleX file (specification §8.5).

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use super::super::{BodyError, Validate, check};
use crate::command::object::{Attachment, MediaHints};
use crate::ids::AttachmentId;
use crate::limits::{
    ATTACHMENT_DESCRIPTION_MAX, ATTACHMENT_MIME_MAX, ATTACHMENT_NAME, ATTACHMENT_SIZE_MAX,
};

/// `attachment.upload`: declares a file. Relay-only (the default) carries `file`; a kept
/// upload (`keep: true`) does not, and its bytes follow as a SimpleX file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    /// The file name shown to readers: 1–255 scalars, no path separator or control character.
    pub name: String,
    /// Exact size in bytes, 1 to the host's limit (at most 1 GiB).
    pub size: u64,
    /// The media type, such as `image/png` (`type/subtype`, ASCII, at most 127 bytes).
    pub mime: String,
    /// SHA3-256 of the bytes, base64url. Readers check it; a kept upload is checked by the host.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
    /// Keep the file permanently on the host (`KEEP_FILES`); absent means `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    /// The upload already on the file servers, for a relay-only upload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<SenderFile>,
    /// Hints for readers' placeholders; the host checks their bounds only.
    #[serde(flatten)]
    pub media: MediaHints,
}

/// A relay-only upload's file: the XFTP sender description of the member's upload, whose keys
/// add recipients and delete the file. Never printed, and wiped when dropped.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderFile {
    /// The description's YAML, at most [`ATTACHMENT_DESCRIPTION_MAX`] bytes.
    pub description: String,
    /// When the file servers said they drop the upload, ms; the host never serves it later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

impl std::fmt::Debug for SenderFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SenderFile")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl Drop for SenderFile {
    fn drop(&mut self) {
        self.description.zeroize();
    }
}

/// `attachment.upload` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uploading {
    /// Host-assigned id; a kept upload's file caption names it ([`super::caption`]).
    pub attachment_id: AttachmentId,
    /// A kept upload: when the host stops waiting for the file. A relay-only one: when it is
    /// removed unless a message carries it. Ms.
    pub expires_at: u64,
    /// A relay-only upload, ready at once (`availability: relay`); absent for a kept one,
    /// whose `attachment.updated` follows the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Attachment>,
}

impl Validate for Upload {
    fn validate(&self) -> Result<(), BodyError> {
        check::text("name", &self.name, ATTACHMENT_NAME)?;
        if self
            .name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
            || matches!(self.name.as_str(), "." | "..")
        {
            return Err(BodyError::bad("name", "not a plain file name"));
        }
        check::range("size", self.size, 1, ATTACHMENT_SIZE_MAX)?;
        if !mime_ok(&self.mime) {
            return Err(BodyError::bad("mime", "not a type/subtype media type"));
        }
        if self.sha3_256.len() != 32 {
            return Err(BodyError::bad("sha3_256", "must be 32 bytes"));
        }
        self.media.check()?;
        match (&self.file, self.keep) {
            (Some(_), true) => Err(BodyError::bad(
                "file",
                "a kept upload is sent, not described",
            )),
            (None, false) => Err(BodyError::bad(
                "file",
                "a relay upload needs its description",
            )),
            (Some(f), false) => f.check(),
            (None, true) => Ok(()),
        }
    }
}

impl SenderFile {
    fn check(&self) -> Result<(), BodyError> {
        if self.description.len() > ATTACHMENT_DESCRIPTION_MAX {
            return Err(BodyError::too_large(
                "file.description",
                ATTACHMENT_DESCRIPTION_MAX,
            ));
        }
        if self.description.is_empty() || !self.description.is_ascii() {
            return Err(BodyError::bad("file.description", "not a file description"));
        }
        if let Some(at) = self.expires_at {
            check::json_safe("file.expires_at", at)?;
        }
        Ok(())
    }
}

/// `type/subtype` of RFC 6838 restricted-name characters, without parameters.
fn mime_ok(mime: &str) -> bool {
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
    };
    mime.len() <= ATTACHMENT_MIME_MAX
        && mime
            .split_once('/')
            .is_some_and(|(t, sub)| token(t) && token(sub))
}
