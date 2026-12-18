//! Column codecs shared by the repositories (`schema.md`, "Conventions").

use rusqlite::types::Type;
use rusqlite::{Error, Row};
use zaun_community_protocol::ids::{
    AttachmentId, AuditId, AutomodRuleId, BanId, BotId, ChannelId, CommandId, CommunityId,
    DmRequestId, ExpressionId, InteractionId, InviteId, LockdownId, MemberId, MessageId,
    PublisherId, RoleId, VoiceSessionId,
};
use zaun_community_protocol::model::MembershipState;

/// An id stored as a fixed-length `BLOB`.
pub(super) trait SqlId: Sized {
    /// Parses exactly the id's length.
    fn from_blob(blob: &[u8]) -> Option<Self>;
}

macro_rules! sql_id {
    ($($t:ty),*) => {$(
        impl SqlId for $t {
            fn from_blob(blob: &[u8]) -> Option<Self> {
                Self::from_slice(blob)
            }
        }
    )*};
}
sql_id!(
    CommunityId,
    MemberId,
    RoleId,
    InviteId,
    ChannelId,
    MessageId,
    BanId,
    AuditId,
    LockdownId,
    AttachmentId,
    VoiceSessionId,
    BotId,
    CommandId,
    InteractionId,
    PublisherId,
    ExpressionId,
    AutomodRuleId,
    DmRequestId
);

/// A conversion failure for column `idx`.
pub(super) fn decode_error(idx: usize, ty: Type, what: &'static str) -> Error {
    Error::FromSqlConversionFailure(idx, ty, what.into())
}

/// Reads a non-NULL id column.
pub(super) fn id<T: SqlId>(row: &Row<'_>, idx: usize) -> rusqlite::Result<T> {
    let blob: Vec<u8> = row.get(idx)?;
    T::from_blob(&blob).ok_or_else(|| decode_error(idx, Type::Blob, "id of the wrong length"))
}

/// Reads a nullable id column.
pub(super) fn opt_id<T: SqlId>(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<T>> {
    let blob: Option<Vec<u8>> = row.get(idx)?;
    blob.map(|b| {
        T::from_blob(&b).ok_or_else(|| decode_error(idx, Type::Blob, "id of the wrong length"))
    })
    .transpose()
}

/// Reads a fixed-length `BLOB` such as a 32-byte hash.
pub(super) fn array<const N: usize>(row: &Row<'_>, idx: usize) -> rusqlite::Result<[u8; N]> {
    let blob: Vec<u8> = row.get(idx)?;
    blob.try_into()
        .map_err(|_| decode_error(idx, Type::Blob, "blob of the wrong length"))
}

/// A `u64` (time, counter) as SQLite's signed `INTEGER`; values above `i64::MAX` are refused.
pub(super) fn int(value: u64) -> rusqlite::Result<i64> {
    i64::try_from(value).map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))
}

/// [`int`] for nullable columns.
pub(super) fn opt_int(value: Option<u64>) -> rusqlite::Result<Option<i64>> {
    value.map(int).transpose()
}

/// Reads a non-negative `INTEGER` column as `u64`.
pub(super) fn uint(row: &Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    let v: i64 = row.get(idx)?;
    u64::try_from(v).map_err(|_| decode_error(idx, Type::Integer, "negative integer"))
}

/// [`uint`] for nullable columns.
pub(super) fn opt_uint(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<u64>> {
    let v: Option<i64> = row.get(idx)?;
    v.map(|v| u64::try_from(v).map_err(|_| decode_error(idx, Type::Integer, "negative integer")))
        .transpose()
}

/// Reads a `TEXT` enum column with `parse`.
pub(super) fn text<T>(
    row: &Row<'_>,
    idx: usize,
    parse: fn(&str) -> Option<T>,
) -> rusqlite::Result<T> {
    let s: String = row.get(idx)?;
    parse(&s).ok_or_else(|| decode_error(idx, Type::Text, "unknown enum value"))
}

/// Reads a nullable `TEXT` enum column with `parse`.
pub(super) fn opt_text<T>(
    row: &Row<'_>,
    idx: usize,
    parse: fn(&str) -> Option<T>,
) -> rusqlite::Result<Option<T>> {
    let s: Option<String> = row.get(idx)?;
    s.map(|s| parse(&s).ok_or_else(|| decode_error(idx, Type::Text, "unknown enum value")))
        .transpose()
}

/// `members.state` text (`schema.md`; specification §6.4): the bare snake_case name.
pub(super) const fn membership_state(state: MembershipState) -> &'static str {
    match state {
        MembershipState::Pending => "pending",
        MembershipState::Probation => "probation",
        MembershipState::Active => "active",
        MembershipState::Suspended => "suspended",
        MembershipState::Banned => "banned",
        MembershipState::Left => "left",
    }
}

/// Parses [`membership_state`] text; `None` for anything else.
pub(crate) fn parse_membership_state(text: &str) -> Option<MembershipState> {
    Some(match text {
        "pending" => MembershipState::Pending,
        "probation" => MembershipState::Probation,
        "active" => MembershipState::Active,
        "suspended" => MembershipState::Suspended,
        "banned" => MembershipState::Banned,
        "left" => MembershipState::Left,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membership_state_text_round_trips() {
        use MembershipState::*;
        for s in [Pending, Probation, Active, Suspended, Banned, Left] {
            assert_eq!(parse_membership_state(membership_state(s)), Some(s));
        }
        assert_eq!(parse_membership_state("owner"), None);
        assert_eq!(parse_membership_state("Active"), None);
    }
}
