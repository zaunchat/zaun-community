//! `source` of `bot.install` and `bot.update`: the signed registry catalog a client installed
//! from, which the host checks offline against its own pinned registry keys (§8.13).

use serde::{Deserialize, Serialize};

use crate::command::BodyError;
use crate::ids::AttachmentId;
use crate::limits::BOT_SOURCE_SIGNATURE_MAX;

/// The registry catalog behind a package, for the bot card's badge.
///
/// The catalog and history are `stored` attachments the owner uploaded, like the package, and
/// consumed with it. The host never fetches anything for them. It verifies the signature with
/// each registry key it pins, then looks for the package's `SHA3-256` in the verified catalog
/// (or the verified history). When nothing verifies, the bot's source is `direct`; a source
/// never makes a package that fails the host's own checks installable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallSource {
    /// A stored attachment holding the exact bytes of the registry's `catalog.json`
    /// (≤ 16 MiB), as served and signed.
    pub catalog: AttachmentId,
    /// The content of `catalog.json.sig`: base64url without padding of the catalog's
    /// signature, trailing ASCII whitespace allowed (≤ 4,608 bytes).
    pub signature: String,
    /// A stored attachment holding the bot's `history/<app_id>.json` (≤ 16 MiB), for a version
    /// that is not one of the catalog's `latest` releases. The catalog names its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<AttachmentId>,
}

impl InstallSource {
    /// The state-free checks, given the command's package attachment.
    ///
    /// # Errors
    /// `BAD_REQUEST{field:"source.signature"}` when blank, `PAYLOAD_TOO_LARGE` over
    /// [`BOT_SOURCE_SIGNATURE_MAX`], `BAD_REQUEST{field:"source.catalog"}` or
    /// `{field:"source.history"}` when an attachment repeats another of the command.
    pub fn check(&self, package: AttachmentId) -> Result<(), BodyError> {
        if self.signature.trim().is_empty() {
            return Err(BodyError::bad("source.signature", "is empty"));
        }
        if self.signature.len() > BOT_SOURCE_SIGNATURE_MAX {
            return Err(BodyError::too_large(
                "source.signature",
                BOT_SOURCE_SIGNATURE_MAX,
            ));
        }
        if self.catalog == package {
            return Err(BodyError::bad(
                "source.catalog",
                "is the package attachment",
            ));
        }
        match self.history {
            Some(h) if h == package || h == self.catalog => Err(BodyError::bad(
                "source.history",
                "repeats the package or catalog attachment",
            )),
            _ => Ok(()),
        }
    }
}
