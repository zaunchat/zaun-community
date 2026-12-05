//! The `.zbot` package file (§4.9):
//! `"ZBOT" ‖ 0x01 ‖ bytes(header) ‖ Signature ‖ bytes(manifest) ‖ bytes(component)`.

use serde::Deserialize;

use super::BotPackage;
use crate::crypto::{self, content_hash, publisher_id};
use crate::encoding::{DecodeError, EncodeError, Reader, Writer};
use crate::ids::PublisherId;
use crate::keys::{SIGNATURE_LEN, Signature};
use crate::limits::{BOT_COMPONENT_MAX, BOT_HEADER_MAX, BOT_MANIFEST_MAX};
use crate::signed::{Signed, SignedError, SignedObject};

/// The file's first four bytes.
pub const PACKAGE_MAGIC: &[u8; 4] = b"ZBOT";
/// The container version byte after the magic.
pub const PACKAGE_VERSION: u8 = 0x01;

/// A `.zbot` file that does not verify.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    /// Not a package file: wrong magic or container version, a part over its limit,
    /// truncated or with trailing bytes, or a header that is not a canonical `BotPackage`.
    #[error("malformed package: {0}")]
    Malformed(#[from] DecodeError),
    /// The publisher signature does not verify (or is not a signature encoding).
    #[error("invalid package signature: {0}")]
    Signature(#[from] SignedError),
    /// The package is unsigned and the host does not accept unsigned packages.
    #[error("unsigned package")]
    Unsigned,
    /// The manifest is not the one the header names.
    #[error("the manifest does not match the header's hash")]
    ManifestHash,
    /// The component is not the one the header names.
    #[error("the component does not match the header's hash")]
    ComponentHash,
    /// The manifest is not JSON with `app_id` and `version` equal to the header's.
    #[error("the manifest's app_id or version differs from the header")]
    Manifest,
}

/// The parts of a `.zbot` file, not yet verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPackage {
    /// The decoded header (read only to find the publisher key until verified).
    pub header: BotPackage,
    /// The header's canonical bytes, which the signature covers.
    pub header_bytes: Vec<u8>,
    /// The 3 374 signature bytes (all zero for an unsigned package).
    pub signature: Vec<u8>,
    /// The manifest JSON bytes.
    pub manifest: Vec<u8>,
    /// The WebAssembly component bytes.
    pub component: Vec<u8>,
}

/// A package whose signature (unless unsigned was allowed), hashes and manifest ids were
/// checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPackage {
    /// The header.
    pub header: BotPackage,
    /// `SHA3-256` of the header bytes: the package's identity.
    pub header_hash: [u8; 32],
    /// The publisher, or `None` for an unsigned development package.
    pub publisher: Option<PublisherId>,
    /// The manifest JSON bytes.
    pub manifest: Vec<u8>,
    /// The component bytes.
    pub component: Vec<u8>,
}

impl VerifiedPackage {
    /// Whether a publisher signed it.
    #[must_use]
    pub const fn signed(&self) -> bool {
        self.publisher.is_some()
    }
}

/// Splits a `.zbot` file into its parts, checking every limit and that nothing trails.
///
/// # Errors
/// [`PackageError::Malformed`].
pub fn parse_package(file: &[u8]) -> Result<ParsedPackage, PackageError> {
    let mut r = Reader::new(file);
    if r.fixed(PACKAGE_MAGIC.len())? != PACKAGE_MAGIC {
        return Err(DecodeError::Invalid("magic").into());
    }
    if r.u8()? != PACKAGE_VERSION {
        return Err(DecodeError::Invalid("container version").into());
    }
    let header_bytes = r.bytes(BOT_HEADER_MAX)?.to_vec();
    let signature = r.fixed(SIGNATURE_LEN)?.to_vec();
    let manifest = r.bytes(BOT_MANIFEST_MAX)?.to_vec();
    let component = r.bytes(BOT_COMPONENT_MAX)?.to_vec();
    r.finish()?;
    let header = BotPackage::decode_unverified(&header_bytes)?;
    Ok(ParsedPackage {
        header,
        header_bytes,
        signature,
        manifest,
        component,
    })
}

/// The two manifest fields that must equal the header's.
#[derive(Deserialize)]
struct ManifestIds {
    app_id: String,
    version: String,
}

/// Verifies the signature under the header's publisher key (`min_suite` 1) before anything
/// else, then both hashes and the manifest's `app_id` and `version`. An unsigned package (an
/// all-zero signature and an all-zero publisher key, §4.9) is accepted only with
/// `allow_unsigned`; an all-zero signature beside a publisher key is a signature that fails.
///
/// # Errors
/// [`PackageError`] naming the first failed check.
pub fn verify_package(
    parsed: ParsedPackage,
    allow_unsigned: bool,
) -> Result<VerifiedPackage, PackageError> {
    let unsigned =
        parsed.signature.iter().all(|b| *b == 0) && parsed.header.publisher_key.is_none();
    let publisher = if unsigned {
        if !allow_unsigned {
            return Err(PackageError::Unsigned);
        }
        None
    } else {
        let sig = Signature::from_bytes(&parsed.signature).map_err(SignedError::from)?;
        // A signature needs a key: the all-zero placeholder is only for unsigned packages.
        let key = parsed
            .header
            .publisher_key
            .as_ref()
            .ok_or(PackageError::Signature(SignedError::Signature(
                crypto::VerifyError::SuiteMismatch {
                    key: 0,
                    sig: parsed.signature.first().copied().unwrap_or(0),
                },
            )))?;
        crypto::verify(key, &sig, BotPackage::CONTEXT, &parsed.header_bytes, 1)
            .map_err(SignedError::from)?;
        Some(publisher_id(key))
    };
    let header = parsed.header;
    if content_hash(&parsed.manifest) != header.manifest_sha3 {
        return Err(PackageError::ManifestHash);
    }
    if content_hash(&parsed.component) != header.component_sha3 {
        return Err(PackageError::ComponentHash);
    }
    let ids: ManifestIds =
        serde_json::from_slice(&parsed.manifest).map_err(|_| PackageError::Manifest)?;
    if ids.app_id != header.app_id || ids.version != header.version {
        return Err(PackageError::Manifest);
    }
    Ok(VerifiedPackage {
        header_hash: content_hash(&parsed.header_bytes),
        header,
        publisher,
        manifest: parsed.manifest,
        component: parsed.component,
    })
}

fn write(
    header: &[u8],
    sig: &[u8],
    manifest: &[u8],
    component: &[u8],
) -> Result<Vec<u8>, EncodeError> {
    let mut w = Writer::new();
    w.fixed(PACKAGE_MAGIC);
    w.u8(PACKAGE_VERSION);
    w.bytes(header, BOT_HEADER_MAX)?;
    w.fixed(sig);
    w.bytes(manifest, BOT_MANIFEST_MAX)?;
    w.bytes(component, BOT_COMPONENT_MAX)?;
    Ok(w.into_bytes())
}

/// Writes a `.zbot` file from a signed header and its parts. The caller computed the
/// header's hashes from these exact `manifest` and `component` bytes.
///
/// # Errors
/// [`EncodeError::OverLimit`] for a part over its limit.
pub fn write_package(
    header: &Signed<BotPackage>,
    manifest: &[u8],
    component: &[u8],
) -> Result<Vec<u8>, EncodeError> {
    write(
        header.bytes(),
        header.signature().as_bytes(),
        manifest,
        component,
    )
}

/// Writes an unsigned development `.zbot` file (§4.9): an all-zero signature, and the header
/// written with the all-zero publisher key whatever `header` holds.
///
/// # Errors
/// [`EncodeError`] for a broken header rule or a part over its limit.
pub fn write_unsigned_package(
    header: &BotPackage,
    manifest: &[u8],
    component: &[u8],
) -> Result<Vec<u8>, EncodeError> {
    let unsigned = BotPackage {
        publisher_key: None,
        ..header.clone()
    };
    write(
        &unsigned.to_bytes()?,
        &[0u8; SIGNATURE_LEN],
        manifest,
        component,
    )
}
