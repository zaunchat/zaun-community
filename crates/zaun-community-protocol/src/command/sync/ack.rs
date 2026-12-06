//! `sync.ack` (§10.5).

use serde::{Deserialize, Serialize};

use crate::command::object::ChannelCursor;
use crate::command::{BodyError, Validate, check};
use crate::limits::ACK_CHANNELS;

/// `sync.ack` (§10.5): the highest contiguous sequence applied per stream. Not
/// idempotency-recorded; lower values are ignored by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ack {
    /// `member_seq`.
    pub member: u64,
    /// ≤ 100 channel cursors, each channel once.
    pub channels: Vec<ChannelCursor>,
}

impl Validate for Ack {
    fn validate(&self) -> Result<(), BodyError> {
        check::json_safe("member", self.member)?;
        check::count("channels", self.channels.len(), ACK_CHANNELS)?;
        check::unique("channels", self.channels.iter().map(|c| &c.channel_id))?;
        self.channels
            .iter()
            .try_for_each(|c| check::json_safe("channels", c.seq))
    }
}
