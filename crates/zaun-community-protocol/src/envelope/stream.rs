//! The event streams (specification §7.4, §9.1).

use serde::{Deserialize, Serialize};

/// An event stream (§7.4, §9.1); also the `stream` of `RESYNC_REQUIRED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    /// A channel's gapless `channel_seq` stream.
    Channel,
    /// The member's gapless `member_seq` stream.
    Member,
    /// Unsequenced live events (signals, `member.removed`, …).
    Live,
}
