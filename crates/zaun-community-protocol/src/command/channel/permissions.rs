//! `channel.permissions.update` (§8.2).

use serde::{Deserialize, Serialize};

use super::rules::check_overrides;
use crate::command::object::{Override, OverrideTarget};
use crate::command::{BodyError, Validate, check};
use crate::ids::ChannelId;
use crate::limits::OVERRIDES_PER_CHANNEL;

/// `channel.permissions.update` (§8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionsUpdate {
    /// The channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// Overrides to create or replace.
    pub set: Vec<Override>,
    /// Override targets to delete.
    pub remove: Vec<OverrideTarget>,
}

impl Validate for PermissionsUpdate {
    /// Both lists ≤ 100, no target twice, at least one entry.
    fn validate(&self) -> Result<(), BodyError> {
        if self.set.is_empty() && self.remove.is_empty() {
            return Err(BodyError::bad("body", "no override to change"));
        }
        check_overrides("set", &self.set)?;
        check::count("remove", self.remove.len(), OVERRIDES_PER_CHANNEL)?;
        let targets = self.set.iter().map(|o| &o.target).chain(&self.remove);
        check::unique("remove", targets)
    }
}
