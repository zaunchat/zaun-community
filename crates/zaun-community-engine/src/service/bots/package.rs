//! Reading and verifying a `.zbot` package (specification §4.9).

use zaun_community_protocol::command::Validate;
use zaun_community_protocol::command::object::Manifest;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::{AttachmentId, CommunityId, PublisherId};
use zaun_community_protocol::signed::{
    PackageError, SUPPORTED_WORLDS, parse_package, verify_package,
};

use crate::repo::attachments;
use crate::repo::attachments::State;
use crate::service::{Ctx, ServiceError, body_error};
use crate::transport::FileRef;

/// A verified package.
#[derive(Debug, Clone)]
pub(crate) struct Package {
    /// `SHA3-256` of the whole file.
    pub sha3: [u8; 32],
    /// The whole file.
    pub bytes: Vec<u8>,
    /// The checked manifest.
    pub manifest: Manifest,
    /// Its JSON as stored.
    pub manifest_json: String,
    /// The signer; `None` when unsigned.
    pub publisher: Option<PublisherId>,
}

/// Verifies `bytes` (§4.9) and the manifest's rules.
///
/// # Errors
/// `INVALID_SIGNATURE{object:"bot_package"}` for a bad or missing signature;
/// `BAD_REQUEST{field:"world"}` for a `zaun:bot` world this host does not run;
/// `BAD_REQUEST{field:"package"}` (or the manifest's field) otherwise.
pub(crate) fn verify(bytes: Vec<u8>, allow_unsigned: bool) -> Result<Package, ServiceError> {
    let parsed = parse_package(&bytes).map_err(|_| ErrorBody::bad_request(Some("package")))?;
    let verified = verify_package(parsed, allow_unsigned).map_err(|e| match e {
        PackageError::Signature(_) | PackageError::Unsigned => {
            ErrorBody::invalid_signature("bot_package")
        }
        _ => ErrorBody::bad_request(Some("package")),
    })?;
    // A world this host cannot run would install and never load.
    if !SUPPORTED_WORLDS.contains(&verified.header.world.as_str()) {
        return Err(ErrorBody::bad_request(Some("world")).into());
    }
    let manifest: Manifest = serde_json::from_slice(&verified.manifest)
        .map_err(|_| ErrorBody::bad_request(Some("manifest")))?;
    manifest.validate().map_err(|e| body_error(&e))?;
    Ok(Package {
        sha3: content_hash(&bytes),
        manifest_json: String::from_utf8_lossy(&verified.manifest).into_owned(),
        manifest,
        publisher: verified.publisher,
        bytes,
    })
}

/// Reads package attachment `a` of the owner (stored, on no message), verifies it and
/// consumes the attachment (its file goes to the trash).
///
/// # Errors
/// `NOT_FOUND` for another member's or a missing attachment, `CONFLICT{invalid_state}` for one
/// not stored or already on a message, `INTERNAL` when the bytes cannot be read, and
/// [`verify`]'s errors.
pub(crate) fn from_attachment(
    ctx: &Ctx<'_>,
    c: CommunityId,
    a: AttachmentId,
    allow_unsigned: bool,
) -> Result<Package, ServiceError> {
    let rec = attachments::get(ctx.tx, c, a)?.ok_or_else(ErrorBody::not_found)?;
    let mine = ctx.operator().is_some() || ctx.actor().is_ok_and(|x| x.id() == rec.uploader);
    if !mine {
        return Err(ErrorBody::not_found().into());
    }
    if rec.state != State::Stored || rec.message.is_some() {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let bytes = ctx
        .host
        .packages
        .0
        .as_ref()
        .and_then(|files| {
            files.read(FileRef {
                community: c,
                attachment: a,
            })
        })
        .ok_or_else(|| ServiceError::Internal("bot package bytes unreadable".into()))?;
    let package = verify(bytes, allow_unsigned)?;
    attachments::delete(ctx.tx, c, a)?;
    Ok(package)
}
