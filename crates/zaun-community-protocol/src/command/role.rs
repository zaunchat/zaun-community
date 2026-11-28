//! Role commands (specification §8.4, permissions §4.2). Responses are
//! [`Role`](super::object::Role) or `{}`.

use serde::{Deserialize, Serialize};

use super::object::{COLOR_MAX, RolePosition};
use super::{BodyError, Validate, check};
use crate::bits::Permissions;
use crate::ids::RoleId;
use crate::json::Patch;
use crate::limits::{ROLE_NAME, ROLES_PER_COMMUNITY};

/// `role.create` (§8.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// 1–100 scalars.
    pub name: String,
    /// `0x000000`–`0xFFFFFF`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// Shown separately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hoist: Option<bool>,
    /// Mentionable by anyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentionable: Option<bool>,
    /// Known bits only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
}

/// `role.update` (§8.4): any of the `role.create` fields.
///
/// SPEC: "any of the fields above" is read as the `role.create` fields (positions change
/// only through `role.reorder`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The role.
    pub role_id: RoleId,
    /// New name.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub name: Patch<String>,
    /// New colour; `null` clears.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub color: Patch<u32>,
    /// New hoist flag.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub hoist: Patch<bool>,
    /// New mentionable flag.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub mentionable: Patch<bool>,
    /// New permission set.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub permissions: Patch<Permissions>,
}

/// `role.delete` (§8.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delete {
    /// The role; never `@everyone`.
    pub role_id: RoleId,
}

/// `role.reorder` (§8.4, permissions §4.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reorder {
    /// `(role_id, position)` pairs; no `@everyone`, unique roles and positions, positions ≥ 1.
    pub positions: Vec<RolePosition>,
}

fn check_color(color: u32) -> Result<(), BodyError> {
    check::range("color", color, 0, COLOR_MAX)
}

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        check::text("name", &self.name, ROLE_NAME)?;
        self.color.map_or(Ok(()), check_color)?;
        self.permissions
            .map_or(Ok(()), |p| check::known_bits("permissions", p))
    }
}

impl Validate for Update {
    /// SPEC: unknown bits already on a role may pass through unchanged (permissions §1.2),
    /// so `permissions` is not checked for unknown bits here; the engine compares with the
    /// stored value. `@everyone` may change only `permissions` (§8.4): any other field is
    /// a bad request.
    fn validate(&self) -> Result<(), BodyError> {
        let others_untouched = self.name.is_keep()
            && self.color.is_keep()
            && self.hoist.is_keep()
            && self.mentionable.is_keep();
        if others_untouched && self.permissions.is_keep() {
            return Err(BodyError::bad("body", "no field to update"));
        }
        if self.role_id.is_everyone() && !others_untouched {
            return Err(BodyError::bad(
                "role_id",
                "@everyone may change only permissions",
            ));
        }
        check::not_null("name", &self.name)?;
        check::not_null("hoist", &self.hoist)?;
        check::not_null("mentionable", &self.mentionable)?;
        check::not_null("permissions", &self.permissions)?;
        if let Some(name) = check::set(&self.name) {
            check::text("name", name, ROLE_NAME)?;
        }
        check::set(&self.color).map_or(Ok(()), |c| check_color(*c))
    }
}

impl Validate for Delete {
    fn validate(&self) -> Result<(), BodyError> {
        check::not_everyone("role_id", [&self.role_id])
    }
}

impl Validate for Reorder {
    fn validate(&self) -> Result<(), BodyError> {
        if self.positions.is_empty() {
            return Err(BodyError::bad("positions", "is empty"));
        }
        check::count("positions", self.positions.len(), ROLES_PER_COMMUNITY)?;
        check::not_everyone("positions", self.positions.iter().map(|p| &p.role_id))?;
        check::unique("positions", self.positions.iter().map(|p| &p.role_id))?;
        check::unique("positions", self.positions.iter().map(|p| &p.position))?;
        match self.positions.iter().any(|p| p.position == 0) {
            true => Err(BodyError::bad("positions", "position 0 is @everyone's")),
            false => Ok(()),
        }
    }
}
