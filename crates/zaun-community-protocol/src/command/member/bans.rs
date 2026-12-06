//! `member.bans` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::object::Ban;
use crate::command::{BodyError, Validate, check};
use crate::ids::BanId;
use crate::limits::PAGE_SMALL;

/// `member.bans` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bans {
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<BanId>,
    /// 1–100.
    pub limit: u32,
}

/// `member.bans` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BanPage {
    /// Ban records.
    pub bans: Vec<Ban>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<BanId>,
}

impl Validate for Bans {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::BanPage;
    use crate::ids::BanId;

    #[test]
    fn ban_page_next_is_absent_on_the_last_page() {
        let last: BanPage = serde_json::from_value(json!({ "bans": [] })).unwrap();
        assert_eq!(last.next, None);
        assert_eq!(serde_json::to_value(&last).unwrap(), json!({ "bans": [] }));
        let id = BanId::from_slice(&[7; 16]).unwrap();
        let page = BanPage {
            bans: Vec::new(),
            next: Some(id),
        };
        let wire = serde_json::to_value(&page).unwrap();
        assert_eq!(wire["next"], serde_json::to_value(id).unwrap());
        assert_eq!(serde_json::from_value::<BanPage>(wire).unwrap(), page);
    }
}
