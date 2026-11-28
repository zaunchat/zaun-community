//! Attachment commands (specification §8.5, "Attachments"). Both are channel-scoped: the
//! channel is the envelope's `channel_id`.
//!
//! The bytes never travel in a Zaun frame. An upload is declared with `attachment.upload`,
//! then sent as an ordinary SimpleX file (XFTP) over the same post-quantum connection, with
//! the caption [`caption`] names. A download is asked for with `attachment.download`, and the
//! host sends the file back the same way. XFTP encrypts each file with a fresh symmetric key
//! that only travels inside the connection's ratchet.

use serde::{Deserialize, Serialize};

use super::{BodyError, Validate, check};
use crate::ids::AttachmentId;
use crate::limits::{ATTACHMENT_MIME_MAX, ATTACHMENT_NAME, ATTACHMENT_SIZE_MAX};

/// What every Zaun file transfer's caption starts with; the attachment id follows.
pub const CAPTION_PREFIX: &str = "zaun-attachment:";

/// The caption of the SimpleX file that carries attachment `id`, either way.
#[must_use]
pub fn caption(id: AttachmentId) -> String {
    format!("{CAPTION_PREFIX}{}", id.to_b64())
}

/// The attachment a caption names, when it is a Zaun caption.
#[must_use]
pub fn parse_caption(text: &str) -> Option<AttachmentId> {
    AttachmentId::from_b64(text.strip_prefix(CAPTION_PREFIX)?).ok()
}

/// `attachment.upload`: declares a file the member is about to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    /// The file name shown to readers: 1–255 scalars, no path separator or control character.
    pub name: String,
    /// Exact size in bytes, 1 to the host's limit (at most 1 GiB).
    pub size: u64,
    /// The media type, such as `image/png` (`type/subtype`, ASCII, at most 127 bytes).
    pub mime: String,
    /// SHA3-256 of the bytes, base64url. The host refuses a file that does not match.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
}

/// `attachment.upload` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uploading {
    /// Host-assigned id; the file's caption names it ([`caption`]).
    pub attachment_id: AttachmentId,
    /// When the host stops waiting for the file, ms.
    pub expires_at: u64,
}

/// `attachment.download`: asks the host to send an attachment's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    /// An attachment of a message in the envelope's channel.
    pub attachment_id: AttachmentId,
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
        Ok(())
    }
}

impl Validate for Download {
    fn validate(&self) -> Result<(), BodyError> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn upload() -> Upload {
        Upload {
            name: "cat.png".into(),
            size: 10,
            mime: "image/png".into(),
            sha3_256: vec![0; 32],
        }
    }

    #[test]
    fn a_plain_upload_is_valid() {
        assert!(upload().validate().is_ok());
    }

    #[test]
    fn names_with_paths_or_controls_are_refused() {
        for name in ["", "a/b", "a\\b", "..", ".", "x\ny", "\u{7f}"] {
            let u = Upload {
                name: name.into(),
                ..upload()
            };
            assert!(u.validate().is_err(), "{name:?}");
        }
    }

    #[test]
    fn size_hash_and_mime_are_checked() {
        let big = Upload {
            size: ATTACHMENT_SIZE_MAX + 1,
            ..upload()
        };
        assert!(big.validate().is_err());
        let empty = Upload {
            size: 0,
            ..upload()
        };
        assert!(empty.validate().is_err());
        let short = Upload {
            sha3_256: vec![0; 31],
            ..upload()
        };
        assert!(short.validate().is_err());
        for mime in ["image", "image/", "/png", "image/png; q=1", "ima ge/png"] {
            let u = Upload {
                mime: mime.into(),
                ..upload()
            };
            assert!(u.validate().is_err(), "{mime:?}");
        }
        let ok = Upload {
            mime: "application/vnd.oasis.opendocument.text".into(),
            ..upload()
        };
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn captions_round_trip_and_reject_others() {
        let id = AttachmentId::random().unwrap();
        assert_eq!(parse_caption(&caption(id)), Some(id));
        assert_eq!(parse_caption("hello"), None);
        assert_eq!(parse_caption("zaun-attachment:not-an-id"), None);
    }
}
