//! Encrypted channel event bodies (ADR-0023, `command::e2ee`).

use crate::prelude::*;

use crate::command::object::Opaque;

/// `e2ee.committed`: the group of the envelope's encrypted channel moved to `epoch`. On the
/// channel stream, in order with its messages: a member applies each commit before opening
/// anything sealed in the epoch it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeCommitted {
    /// The new epoch.
    pub epoch: u64,
    /// Who committed.
    pub committer: MemberId,
    /// The MLS commit (a public message).
    pub commit: Opaque,
}

/// `e2ee.welcome`: this member was added to an encrypted channel's group. It fetches the
/// tree with `e2ee.group.get` and joins at `epoch`; messages sealed before it are not for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeWelcome {
    /// The channel.
    pub channel_id: ChannelId,
    /// The epoch the member joins in.
    pub epoch: u64,
    /// The MLS welcome, with only this member's group secrets.
    pub welcome: Opaque,
}

/// `e2ee.key_packages.low`: the host holds few one-time key packages for this member; the
/// client publishes more (`e2ee.key_packages.publish`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeKeyPackagesLow {
    /// One-time key packages left.
    pub held: u32,
}
