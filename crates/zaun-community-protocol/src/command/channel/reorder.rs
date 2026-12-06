//! `channel.reorder` (§8.2).

use serde::{Deserialize, Serialize};

use crate::command::object::ChannelPosition;
use crate::command::{BodyError, Validate, check};
use crate::limits::CHANNELS_PER_COMMUNITY;

/// `channel.reorder` (§8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reorder {
    /// 1–500 entries, each channel at most once.
    pub positions: Vec<ChannelPosition>,
}

impl Validate for Reorder {
    fn validate(&self) -> Result<(), BodyError> {
        if self.positions.is_empty() {
            return Err(BodyError::bad("positions", "is empty"));
        }
        check::count("positions", self.positions.len(), CHANNELS_PER_COMMUNITY)?;
        check::unique("positions", self.positions.iter().map(|p| &p.channel_id))?;
        if self
            .positions
            .iter()
            .any(|p| p.parent_id == Some(p.channel_id))
        {
            return Err(BodyError::bad(
                "positions",
                "a channel cannot be its own parent",
            ));
        }
        Ok(())
    }
}
