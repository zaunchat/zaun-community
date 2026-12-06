//! `channel.delete` (§8.2).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate};
use crate::ids::ChannelId;

/// `channel.delete` (§8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Delete {
    /// The channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
}

impl Validate for Delete {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
