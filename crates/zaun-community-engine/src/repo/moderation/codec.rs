//! Column codecs for the moderation repositories ([`crate::repo::moderation::lockdowns`],
//! [`crate::repo::moderation::reports`]); the shared `repo::sql` codecs are private to `repo`.

use rusqlite::types::Type;
use rusqlite::{Error, Row};
use zaun_community_protocol::ids::{
    ChannelId, CommunityId, LockdownId, MemberId, MessageId, ReportId,
};

/// An id stored as a fixed-length `BLOB`.
pub(crate) trait Blob: Sized {
    /// Parses exactly the id's length.
    fn from_blob(blob: &[u8]) -> Option<Self>;
}

macro_rules! blob_id {
    ($($t:ty),*) => {$(
        impl Blob for $t {
            fn from_blob(blob: &[u8]) -> Option<Self> {
                Self::from_slice(blob)
            }
        }
    )*};
}
blob_id!(
    CommunityId,
    MemberId,
    ChannelId,
    MessageId,
    LockdownId,
    ReportId
);

/// A conversion failure for column `idx`.
pub(crate) fn bad(idx: usize, ty: Type, what: &'static str) -> Error {
    Error::FromSqlConversionFailure(idx, ty, what.into())
}

/// Reads a non-NULL id column.
pub(crate) fn id<T: Blob>(row: &Row<'_>, idx: usize) -> rusqlite::Result<T> {
    let blob: Vec<u8> = row.get(idx)?;
    T::from_blob(&blob).ok_or_else(|| bad(idx, Type::Blob, "id of the wrong length"))
}

/// Reads a nullable id column.
pub(crate) fn opt_id<T: Blob>(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<T>> {
    let blob: Option<Vec<u8>> = row.get(idx)?;
    blob.map(|b| T::from_blob(&b).ok_or_else(|| bad(idx, Type::Blob, "id of the wrong length")))
        .transpose()
}

/// A `u64` as SQLite's signed `INTEGER`; values above `i64::MAX` are refused.
pub(crate) fn int(value: u64) -> rusqlite::Result<i64> {
    i64::try_from(value).map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))
}

/// Reads a non-negative `INTEGER` column.
pub(crate) fn uint(row: &Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    let v: i64 = row.get(idx)?;
    u64::try_from(v).map_err(|_| bad(idx, Type::Integer, "negative integer"))
}

/// Reads a nullable non-negative `INTEGER` column.
pub(crate) fn opt_uint(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<u64>> {
    let v: Option<i64> = row.get(idx)?;
    v.map(|v| u64::try_from(v).map_err(|_| bad(idx, Type::Integer, "negative integer")))
        .transpose()
}

/// Reads a `TEXT` enum column with `parse`.
pub(crate) fn text<T>(
    row: &Row<'_>,
    idx: usize,
    parse: fn(&str) -> Option<T>,
) -> rusqlite::Result<T> {
    let s: String = row.get(idx)?;
    parse(&s).ok_or_else(|| bad(idx, Type::Text, "unknown enum value"))
}
