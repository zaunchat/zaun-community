//! `member.get_many` (§8.3): several members by id in one exchange.

use crate::prelude::*;

use crate::command::object::Member;

/// Members asked for in one `member.get_many`, at most.
pub const GET_MANY_MAX: usize = 100;

/// `member.get_many` (§8.3): the members a client shows but has not loaded (the authors of
/// a history page, the people mentioned, the members online), without listing everyone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GetMany {
    /// 1–100 distinct member ids.
    pub member_ids: Vec<MemberId>,
}

impl Validate for GetMany {
    fn validate(&self) -> Result<(), BodyError> {
        if self.member_ids.is_empty() {
            return Err(BodyError::bad("member_ids", "at least one member"));
        }
        check::count("member_ids", self.member_ids.len(), GET_MANY_MAX)?;
        check::unique("member_ids", &self.member_ids)
    }
}

/// `member.get_many` response. An id in neither list did not fit the byte budget (§12
/// "Paged responses"): the client asks for it again.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Members {
    /// The members `member.get` would show, in the request's order.
    pub members: Vec<Member>,
    /// The ids `member.get` would answer `NOT_FOUND` for (left, banned, unknown, or
    /// `pending` to a viewer without `APPROVE_MEMBERS`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<MemberId>,
}
