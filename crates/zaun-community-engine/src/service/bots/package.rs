//! Reading and verifying a `.zbot` package (specification §4.9).

use zaun_community_protocol::command::Validate;
use zaun_community_protocol::command::object::Manifest;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, PublisherId};
use zaun_community_protocol::signed::{
    PackageError, SUPPORTED_WORLDS, host_runs, parse_package, reviews, verify_package,
};

use crate::bot_source::PackageFacts;
use crate::prelude::*;
use crate::repo::attachments;
use crate::repo::attachments::State;
use crate::service::body_error;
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
    /// What a registry catalog lists about it.
    pub facts: PackageFacts,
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
    if !host_runs(&verified.header.world) {
        let mut e = ErrorBody::bad_request(Some("world"));
        e.message = world_refusal(&verified.header.world);
        return Err(e.into());
    }
    let manifest: Manifest = serde_json::from_slice(&verified.manifest)
        .map_err(|_| ErrorBody::bad_request(Some("manifest")))?;
    manifest.validate().map_err(|e| body_error(&e))?;
    // Only a bot built for a world with `on-review` can review (§8.13 "Review").
    if manifest.capabilities.review && !reviews(&verified.header.world) {
        return Err(ErrorBody::bad_request(Some("manifest.capabilities.review")).into());
    }
    let sha3 = content_hash(&bytes);
    let facts = PackageFacts {
        sha3,
        size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        header_hash: verified.header_hash,
        manifest_sha3: verified.header.manifest_sha3,
        publisher: verified.publisher,
        app_id: verified.header.app_id.clone(),
        version: verified.header.version.clone(),
    };
    Ok(Package {
        facts,
        sha3,
        manifest_json: String::from_utf8_lossy(&verified.manifest).into_owned(),
        manifest,
        publisher: verified.publisher,
        bytes,
    })
}

/// The worlds `bot.list` reports: [`SUPPORTED_WORLDS`] when this host runs bots (`on`).
pub(crate) fn worlds(on: bool) -> Vec<String> {
    if !on {
        return Vec::new();
    }
    SUPPORTED_WORLDS.iter().map(|w| (*w).to_owned()).collect()
}

/// The message of a `world` refusal: what the package needs and what this host runs, so a
/// client can say a newer zaun-host is needed (ADR-0021).
pub(crate) fn world_refusal(world: &str) -> String {
    let first = SUPPORTED_WORLDS.first().copied().unwrap_or_default();
    let last = SUPPORTED_WORLDS.last().copied().unwrap_or_default();
    let last = last.strip_prefix("zaun:bot/bot@").unwrap_or(last);
    format!("built for {world}; this host runs {first} to {last}")
}

/// Reads package attachment `a` of the owner (stored, on no message), verifies it and
/// consumes the attachment (its file goes to the trash).
///
/// # Errors
/// As [`read_attachment`], and [`verify`]'s errors.
pub(crate) fn from_attachment(
    ctx: &Ctx<'_>,
    c: CommunityId,
    a: AttachmentId,
    allow_unsigned: bool,
) -> Result<Package, ServiceError> {
    let bytes = read_attachment(ctx, c, a, None)?;
    let package = verify(bytes, allow_unsigned)?;
    attachments::delete(ctx.tx, c, a)?;
    Ok(package)
}

/// The bytes of attachment `a`, which the owner (or the operator) uploaded and which is
/// stored and on no message. It is not consumed. `limit` is a largest size and the field it
/// names in the refusal.
///
/// # Errors
/// `NOT_FOUND` for another member's or a missing attachment, `CONFLICT{invalid_state}` for one
/// not stored or already on a message, `PAYLOAD_TOO_LARGE{field}` over `limit`, `INTERNAL`
/// when the bytes cannot be read.
pub(crate) fn read_attachment(
    ctx: &Ctx<'_>,
    c: CommunityId,
    a: AttachmentId,
    limit: Option<(u64, &'static str)>,
) -> Result<Vec<u8>, ServiceError> {
    let rec = attachments::get(ctx.tx, c, a)?.ok_or_else(ErrorBody::not_found)?;
    let mine = ctx.operator().is_some() || ctx.actor().is_ok_and(|x| x.id() == rec.uploader);
    if !mine {
        return Err(ErrorBody::not_found().into());
    }
    if rec.state != State::Stored || rec.message.is_some() {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let too_large = |(max, field): (u64, &'static str)| {
        let mut e = ErrorBody::payload_too_large(max);
        e.extras.field = Some(field.to_owned());
        ServiceError::from(e)
    };
    if let Some(l) = limit.filter(|(max, _)| rec.size > *max) {
        return Err(too_large(l));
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
    match limit {
        Some(l) if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > l.0 => Err(too_large(l)),
        _ => Ok(bytes),
    }
}
