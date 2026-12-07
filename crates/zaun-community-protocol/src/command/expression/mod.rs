//! Custom emoji and sticker commands (specification §8.16). Each file holds one command's
//! body, its state-free checks and its response. Creating, renaming and deleting need
//! `MANAGE_EMOJIS`; fetching an image needs only membership.

mod create;
mod delete;
mod fetch;
mod update;
mod upload;

pub use create::Create;
pub use delete::Delete;
pub use fetch::{Fetch, Fetched, FetchedPart};
pub use update::Update;
pub use upload::{Upload, Uploaded};

use super::{BodyError, check};

/// A SHA3-256 field: 32 bytes.
fn hash(field: &str, bytes: &[u8]) -> Result<(), BodyError> {
    if bytes.len() == 32 {
        Ok(())
    } else {
        Err(BodyError::bad(field, "must be 32 bytes"))
    }
}

/// A sticker description, when present: 1–100 scalars.
fn description(value: Option<&String>) -> Result<(), BodyError> {
    match value {
        Some(d) => check::text("description", d, crate::expression::STICKER_DESCRIPTION),
        None => Ok(()),
    }
}
