//! Custom emoji, sticker and avatar images in a bundle (§8.16, §8.3, ADR-0013). An
//! `expressions` or `member_avatars` row carries its image in a bundle-only `image` column: read from the exporter's store, and on
//! import checked against the row's SHA3-256 and written to the importer's store (not in a
//! preview). An image an import wrote and then rolled back is named by no expression, so
//! the next start's orphan sweep removes it.

use rusqlite::types::Value;
use zaun_community_protocol::avatar::ANIMATED_BYTES_MAX;
use zaun_community_protocol::crypto::Sha3Hasher;
use zaun_community_protocol::ids::CommunityId;

use crate::export::{ExportError, ImportError};
use crate::expression_store::ExpressionStore;

/// The bundle-only column.
pub(super) const IMAGE: &str = "image";

fn hash_of(columns: &[String], row: &[Value]) -> Option<[u8; 32]> {
    let i = columns.iter().position(|c| c == "sha3_256")?;
    match row.get(i)? {
        Value::Blob(b) => b.as_slice().try_into().ok(),
        _ => None,
    }
}

/// Puts the image into the row's `image` column; `false` when the store no longer has it
/// (the row is then left out, as a missing attachment is).
///
/// # Errors
/// [`ExportError`] for a malformed row or a store failure.
pub(super) fn export_image(
    store: &dyn ExpressionStore,
    c: CommunityId,
    columns: &[String],
    row: &mut [Value],
) -> Result<bool, ExportError> {
    let bad = || ExportError::Encode("an expression row".into());
    let hash = hash_of(columns, row).ok_or_else(bad)?;
    let at = columns
        .iter()
        .position(|col| col == IMAGE)
        .ok_or_else(bad)?;
    // The largest image the store keeps: an animated avatar's (a sticker's is smaller).
    let max = usize::try_from(ANIMATED_BYTES_MAX).unwrap_or(usize::MAX);
    match store.read(c, &hash, 0, max)? {
        Some(bytes) => {
            row[at] = Value::Blob(bytes);
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Takes the image out of the row, checks it against the row's hash and stores it.
///
/// # Errors
/// [`ImportError::Format`] for a missing or mismatched image; I/O errors.
pub(super) fn import_image(
    store: Option<&dyn ExpressionStore>,
    c: CommunityId,
    columns: &[String],
    row: &mut Vec<Value>,
) -> Result<(), ImportError> {
    let bad = |why: &str| ImportError::Format(format!("an expression {why}"));
    let at = columns
        .iter()
        .position(|col| col == IMAGE)
        .ok_or_else(|| bad("row without its image"))?;
    let hash = hash_of(columns, row).ok_or_else(|| bad("row without its hash"))?;
    let Value::Blob(image) = row.remove(at) else {
        return Err(bad("image that is not bytes"));
    };
    let mut h = Sha3Hasher::new();
    h.update(&image);
    if h.finalize() != hash {
        return Err(bad("image that does not match its hash"));
    }
    if let Some(store) = store {
        store.put(c, &hash, &image)?;
    }
    Ok(())
}
