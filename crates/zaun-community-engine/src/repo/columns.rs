//! Column helpers of the member and role repositories ([`crate::repo::bans`],
//! [`crate::repo::members::admin`], [`crate::repo::roles::admin`]). They mirror the private
//! `repo::sql` codecs, which these files (declared from `service::member`) cannot reach.

use rusqlite::types::Type;
use rusqlite::{Error, Row};

/// A conversion failure for column `idx`.
fn bad(idx: usize, ty: Type, what: &'static str) -> Error {
    Error::FromSqlConversionFailure(idx, ty, what.into())
}

/// A `u64` as SQLite's signed `INTEGER`; values above `i64::MAX` are refused.
pub fn int(value: u64) -> rusqlite::Result<i64> {
    i64::try_from(value).map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))
}

/// An optional `u64` as an optional `INTEGER`.
pub fn opt_int(value: Option<u64>) -> rusqlite::Result<Option<i64>> {
    value.map(int).transpose()
}

/// Reads a non-negative `INTEGER` column.
pub fn uint(row: &Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    let v: i64 = row.get(idx)?;
    u64::try_from(v).map_err(|_| bad(idx, Type::Integer, "negative integer"))
}

/// Reads a non-NULL id column with `parse` (an id type's `from_slice`).
pub fn id<T>(row: &Row<'_>, idx: usize, parse: fn(&[u8]) -> Option<T>) -> rusqlite::Result<T> {
    let blob: Vec<u8> = row.get(idx)?;
    parse(&blob).ok_or_else(|| bad(idx, Type::Blob, "id of the wrong length"))
}
