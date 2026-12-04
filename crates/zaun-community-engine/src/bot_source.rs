//! Where an installed bot came from (`BotCard.source`, `integration.md` section 5).
//!
//! The engine never decides a source itself and never verifies a registry catalog: it has no
//! registry keys and no registry code. For `bot.install` and `bot.update` with a `source`, it
//! reads the catalog and history attachments and asks the host's [`SourceVerifier`], which
//! checks them offline against the registry keys the operator configured. The engine stores
//! what the verifier answers and enforces `[bots] install_policy` on it.

use std::fmt;

use zaun_community_protocol::command::object::BotSource;
use zaun_community_protocol::ids::PublisherId;

/// What the host knows about a verified package, for matching it with a catalog release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFacts {
    /// `SHA3-256` of the whole file.
    pub sha3: [u8; 32],
    /// Its size, bytes.
    pub size: u64,
    /// `SHA3-256` of the signed header bytes.
    pub header_hash: [u8; 32],
    /// The header's `SHA3-256` of the manifest bytes.
    pub manifest_sha3: [u8; 32],
    /// The signing key's id; `None` when unsigned.
    pub publisher: Option<PublisherId>,
    /// The header's app id.
    pub app_id: String,
    /// The header's version.
    pub version: String,
}

/// The files an app sent with `source`: the exact `catalog.json` bytes, its signature and,
/// for a version not in `latest`, the bot's history file.
#[derive(Clone, Copy)]
pub struct SourceFiles<'a> {
    /// `catalog.json`, as signed.
    pub catalog: &'a [u8],
    /// The content of `catalog.json.sig`.
    pub signature: &'a str,
    /// `history/<app_id>.json`, when sent.
    pub history: Option<&'a [u8]>,
}

impl fmt::Debug for SourceFiles<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceFiles")
            .field("catalog", &self.catalog.len())
            .field("signature", &self.signature.len())
            .field("history", &self.history.map(<[u8]>::len))
            .finish()
    }
}

/// Decides the source of an app install offline. The host implements it with the registry
/// library and its configured keys.
pub trait SourceVerifier: Send {
    /// The source of `package` given `files`, at `now_ms`. Anything that does not verify is
    /// [`BotSource::direct`]; this never fails the install.
    fn verify(&self, files: SourceFiles<'_>, package: &PackageFacts, now_ms: u64) -> BotSource;
}

/// The engine's [`SourceVerifier`], if the host set one. Without one, every app-sent source
/// is `direct`.
#[derive(Default)]
pub struct SourceSlot(pub Option<Box<dyn SourceVerifier>>);

impl fmt::Debug for SourceSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() {
            "SourceSlot(set)"
        } else {
            "SourceSlot(none)"
        })
    }
}
