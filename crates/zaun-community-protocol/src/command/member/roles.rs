//! `member.roles.update` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate, check};
use crate::ids::{MemberId, RoleId};
use crate::limits::ROLES_PER_MEMBER;

/// `member.roles.update` (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolesUpdate {
    /// The member.
    pub member_id: MemberId,
    /// Roles to assign; never `@everyone`.
    pub add: Vec<RoleId>,
    /// Roles to remove; never `@everyone`.
    pub remove: Vec<RoleId>,
}

impl Validate for RolesUpdate {
    /// `@everyone` is never listed; no role twice (across both lists); at least one entry.
    fn validate(&self) -> Result<(), BodyError> {
        if self.add.is_empty() && self.remove.is_empty() {
            return Err(BodyError::bad("body", "no role to change"));
        }
        check::count("add", self.add.len(), ROLES_PER_MEMBER)?;
        check::count("remove", self.remove.len(), ROLES_PER_MEMBER)?;
        check::not_everyone("add", &self.add)?;
        check::not_everyone("remove", &self.remove)?;
        check::unique("add", &self.add)?;
        check::unique("remove", self.add.iter().chain(&self.remove))
    }
}
