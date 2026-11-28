//! Body decoding and the state-free checks shared by every command group.

mod codec;

pub(crate) use codec::{decode, nullable, opt_bytes};

use std::collections::BTreeSet;

use super::BodyError;
use crate::bits::Permissions;
use crate::ids::RoleId;
use crate::json::Patch;
use crate::limits::text_within;

/// Largest integer a JSON number carries exactly (specification §2: numbers are < 2^53).
pub const JSON_SAFE_MAX: u64 = (1 << 53) - 1;

/// Human text: above `max` scalars (or 4× bytes) is too large; below `min` is a bad request.
pub(crate) fn text(field: &str, value: &str, (min, max): (usize, usize)) -> Result<(), BodyError> {
    if !text_within(value, (0, max)) {
        Err(BodyError::too_large(field, max))
    } else if value.chars().count() < min {
        Err(BodyError::bad(
            field,
            format!("needs at least {min} characters"),
        ))
    } else {
        Ok(())
    }
}

/// [`text`] for an optional field.
pub(crate) fn opt_text(
    field: &str,
    value: Option<&str>,
    bounds: (usize, usize),
) -> Result<(), BodyError> {
    value.map_or(Ok(()), |v| text(field, v, bounds))
}

/// An update field that may not be cleared with `null`.
pub(crate) fn not_null<T>(field: &str, value: &Patch<T>) -> Result<(), BodyError> {
    match value {
        Patch::Clear => Err(BodyError::bad(field, "may not be null")),
        Patch::Keep | Patch::Set(_) => Ok(()),
    }
}

/// The value set by an update field, if any.
pub(crate) const fn set<T>(value: &Patch<T>) -> Option<&T> {
    match value {
        Patch::Set(v) => Some(v),
        Patch::Keep | Patch::Clear => None,
    }
}

/// `lo ≤ value ≤ hi`, else a bad request.
pub(crate) fn range<T: PartialOrd + std::fmt::Display>(
    field: &str,
    value: T,
    lo: T,
    hi: T,
) -> Result<(), BodyError> {
    if lo <= value && value <= hi {
        Ok(())
    } else {
        Err(BodyError::bad(
            field,
            format!("must be between {lo} and {hi}"),
        ))
    }
}

/// A JSON number below 2^53 (timestamps and sequence numbers, §2).
pub(crate) fn json_safe(field: &str, value: u64) -> Result<(), BodyError> {
    range(field, value, 0, JSON_SAFE_MAX)
}

/// A page `limit`: 1 ≤ limit ≤ max.
pub(crate) fn page(value: u32, max: usize) -> Result<(), BodyError> {
    range(
        "limit",
        u64::from(value),
        1,
        u64::try_from(max).unwrap_or(u64::MAX),
    )
}

/// At most `max` entries, else too large.
pub(crate) fn count(field: &str, len: usize, max: usize) -> Result<(), BodyError> {
    if len > max {
        Err(BodyError::too_large(field, max))
    } else {
        Ok(())
    }
}

/// No entry repeats.
pub(crate) fn unique<'a, T: Ord + 'a>(
    field: &str,
    items: impl IntoIterator<Item = &'a T>,
) -> Result<(), BodyError> {
    let mut seen = BTreeSet::new();
    if items.into_iter().all(|item| seen.insert(item)) {
        Ok(())
    } else {
        Err(BodyError::bad(field, "contains a duplicate"))
    }
}

/// Not the `@everyone` role.
pub(crate) fn not_everyone<'a>(
    field: &str,
    roles: impl IntoIterator<Item = &'a RoleId>,
) -> Result<(), BodyError> {
    if roles.into_iter().any(RoleId::is_everyone) {
        Err(BodyError::bad(field, "@everyone may not be listed"))
    } else {
        Ok(())
    }
}

/// A command that sets bits may set only known ones (permissions §1.2).
pub(crate) fn known_bits(field: &str, bits: Permissions) -> Result<(), BodyError> {
    if Permissions::KNOWN.contains(bits) {
        Ok(())
    } else {
        Err(BodyError::bad(field, "sets an unknown permission bit"))
    }
}

/// A Unicode emoji sequence of at most 64 bytes (§8.5).
///
/// SPEC: full emoji validation needs the Unicode emoji tables; this checks only what is
/// state-free and table-free: non-empty, ≤ 64 bytes, no whitespace or control characters,
/// at least one non-ASCII scalar (keycaps such as `1️⃣` contain ASCII plus U+20E3).
pub(crate) fn emoji(field: &str, value: &str) -> Result<(), BodyError> {
    if value.len() > crate::limits::EMOJI_MAX_BYTES {
        return Err(BodyError::too_large(field, crate::limits::EMOJI_MAX_BYTES));
    }
    let plausible =
        !value.is_ascii() && !value.chars().any(|c| c.is_whitespace() || c.is_control());
    if plausible {
        Ok(())
    } else {
        Err(BodyError::bad(field, "is not an emoji"))
    }
}
