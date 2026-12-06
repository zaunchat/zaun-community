//! `ExportManifest` (ctx `zaun/v1/export-manifest`, ADR-0013): the signed table of contents of
//! a `zaun-export/v1` bundle. Every chunk of the bundle is named here with its size and
//! `SHA3-256`, so the manifest's signature covers the whole bundle.

use super::error::SignedError;
use super::object::{FORMAT_V1, Signed, SignedObject, read_format};
use crate::crypto::Context;
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::CommunityId;
use crate::json::SignedJson;
use crate::keys::PublicKey;

/// The bundle format this manifest describes.
pub const EXPORT_FORMAT: &str = "zaun-export/v1";
/// At most this many chunks.
pub const MANIFEST_ENTRIES_MAX: usize = 1 << 20;
/// Bytes per chunk name.
pub const ENTRY_NAME_MAX: usize = 128;

/// One chunk: what it is, its length and its `SHA3-256`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    /// `table/<table>/<n>` or `file/<attachment id>/<n>`.
    pub name: String,
    /// Bytes.
    pub size: u64,
    /// `SHA3-256` of the chunk.
    pub sha3_256: [u8; 32],
}

/// Signed by the exporting host's key (and, in a later version, the root key when the owner
/// exports). The key is inside the bytes: an importer trusts it only once it matches a host
/// delegation signed by the community's root (ADR-0013).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportManifest {
    /// 3: the community (field 2 is the fixed `bundle_format`, [`EXPORT_FORMAT`]).
    pub community_id: CommunityId,
    /// 4: the exporting host's key; the signer.
    pub host_public_key: PublicKey,
    /// 5: the exporter's `host.db` schema version.
    pub schema_version: u32,
    /// 6: the descriptor revision the exporter held.
    pub revision: u64,
    /// 7: the delegation epoch the exporter held.
    pub delegation_epoch: u64,
    /// 8: ms since the epoch.
    pub exported_at: u64,
    /// 9: every chunk, in bundle order.
    pub entries: Vec<ManifestEntry>,
}

impl Encode for ExportManifest {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u8(FORMAT_V1);
        w.string(EXPORT_FORMAT, EXPORT_FORMAT.len())?;
        w.put(&self.community_id)?;
        w.put(&self.host_public_key)?;
        w.u32(self.schema_version);
        w.u64(self.revision);
        w.u64(self.delegation_epoch);
        w.u64(self.exported_at);
        w.list(&self.entries, MANIFEST_ENTRIES_MAX, |w, e| {
            if e.name.is_empty() {
                return Err(EncodeError::Invalid("entry name"));
            }
            w.string(&e.name, ENTRY_NAME_MAX)?;
            w.u64(e.size);
            w.fixed(&e.sha3_256);
            Ok(())
        })
    }
}

impl Decode for ExportManifest {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        if r.string(EXPORT_FORMAT.len())? != EXPORT_FORMAT {
            return Err(DecodeError::Invalid("export format"));
        }
        Ok(Self {
            community_id: r.get()?,
            host_public_key: r.get()?,
            schema_version: r.u32()?,
            revision: r.u64()?,
            delegation_epoch: r.u64()?,
            exported_at: r.u64()?,
            entries: r.list(MANIFEST_ENTRIES_MAX, |r| {
                let name = r.string(ENTRY_NAME_MAX)?;
                if name.is_empty() {
                    return Err(DecodeError::Invalid("entry name"));
                }
                Ok(ManifestEntry {
                    name: name.to_owned(),
                    size: r.u64()?,
                    sha3_256: r.array()?,
                })
            })?,
        })
    }
}

impl SignedObject for ExportManifest {
    const CONTEXT: Context = Context::ExportManifest;
}

impl ExportManifest {
    /// Verifies a manifest under the host key inside its own bytes (§3.6 exception). Only
    /// fields 1–4 are read before verification, to reach the key at its fixed offset; the
    /// rest is decoded once, after the signature verified. The key decides nothing else: the
    /// importer must then match it to a delegation the community's root signed.
    ///
    /// # Errors
    /// [`SignedError`] when the header does not read, the signature does not verify, or the
    /// verified bytes do not decode.
    pub fn verify_self_signed(
        json: &SignedJson,
        min_suite: u8,
    ) -> Result<Signed<Self>, SignedError> {
        let key = claimed_host_key(&json.bytes)?;
        Signed::<Self>::from_json(json, &key, min_suite)
    }
}

/// The **claimed** signer: field 4, after `format`, the exact `bundle_format` string and
/// `community_id`. Read from unverified bytes; nothing past it is decoded.
fn claimed_host_key(bytes: &[u8]) -> Result<PublicKey, DecodeError> {
    let mut r = Reader::new(bytes);
    read_format(&mut r)?;
    if r.string(EXPORT_FORMAT.len())? != EXPORT_FORMAT {
        return Err(DecodeError::Invalid("export format"));
    }
    let _community: CommunityId = r.get()?;
    r.get()
}
