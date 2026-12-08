//! `member.unban` (§8.3).

use crate::prelude::*;

use crate::ids::BanId;
use crate::limits::REASON_MAX;

/// `member.unban` (§8.3): exactly one of `ban_id` and `member_id` (the member's ban).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unban {
    /// The ban record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ban_id: Option<BanId>,
    /// The banned member: lifts their ban.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_id: Option<MemberId>,
    /// ≤ 512 scalars (audited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Validate for Unban {
    fn validate(&self) -> Result<(), BodyError> {
        if self.ban_id.is_some() == self.member_id.is_some() {
            return Err(BodyError::bad(
                "ban_id",
                "exactly one of ban_id and member_id",
            ));
        }
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_ban_id_or_a_member_id() {
        let id = BanId::from_slice(&[7; 16])
            .map(|b| b.to_b64())
            .unwrap_or_default();
        let ok = |v: serde_json::Value| {
            serde_json::from_value::<Unban>(v).is_ok_and(|u| u.validate().is_ok())
        };
        assert!(ok(json!({ "ban_id": id })));
        assert!(ok(json!({ "member_id": id, "reason": "appeal" })));
        assert!(!ok(json!({})));
        assert!(!ok(json!({ "ban_id": id, "member_id": id })));
    }
}
