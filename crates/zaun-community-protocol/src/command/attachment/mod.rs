//! Attachment commands (specification §8.5, "Attachments"). All are channel-scoped: the
//! channel is the envelope's `channel_id`.
//!
//! The bytes never travel in a Zaun frame. By default an upload is relay-only: the member
//! puts the file on the XFTP servers and hands the host the upload's sender description in
//! `attachment.upload`; the host keeps only that, never the bytes, until the servers drop the
//! file. A kept upload (`keep: true`, `KEEP_FILES`) is sent to the host as an ordinary SimpleX
//! file over the same post-quantum connection, with the caption [`caption`] names, and the
//! host stores it. A download is asked for with `attachment.download`, and the host sends the
//! file back as an ordinary SimpleX file either way. XFTP encrypts each file with a fresh
//! symmetric key that only travels inside the connection's ratchet.

#[cfg(test)]
mod tests;
mod upload;

use serde::{Deserialize, Serialize};

pub use upload::{SenderFile, Upload, Uploading};

use super::{BodyError, Validate};
use crate::ids::AttachmentId;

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

/// `attachment.download`: asks the host to send an attachment's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    /// An attachment of a message in the envelope's channel.
    pub attachment_id: AttachmentId,
}

impl Validate for Download {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `attachment.keep`: makes a relay-only attachment permanent before it expires; the host
/// fetches the file and stores it (`KEEP_FILES` in the channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keep {
    /// A relay-only attachment of a message in the envelope's channel.
    pub attachment_id: AttachmentId,
}

impl Validate for Keep {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
