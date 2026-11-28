//! State-free checks of the synchronization commands.

use super::{Ack, Events, Resume, Snapshot, SnapshotPart};
use crate::command::object::Stream;
use crate::command::{BodyError, Validate, check};
use crate::limits::{ACK_CHANNELS, PAGE_LARGE, RESUME_CHANNELS, SNAPSHOT_PAGE};

impl Validate for Snapshot {
    /// The `community` part has one item, so it takes no `after`.
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(limit) = self.limit {
            check::page(limit, SNAPSHOT_PAGE)?;
        }
        if self.part == SnapshotPart::Community && self.after.is_some() {
            return Err(BodyError::bad("after", "the community part has one item"));
        }
        Ok(())
    }
}

impl Validate for Events {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_LARGE)?;
        check::json_safe("after", self.after)?;
        match (self.stream, self.channel_id) {
            (Stream::Channel, None) => Err(BodyError::bad(
                "channel_id",
                "required for the channel stream",
            )),
            (Stream::Member, Some(_)) => Err(BodyError::bad(
                "channel_id",
                "not allowed for the member stream",
            )),
            (Stream::Live, _) => Err(BodyError::bad(
                "stream",
                "the live stream is not recoverable",
            )),
            (Stream::Channel, Some(_)) | (Stream::Member, None) => Ok(()),
        }
    }
}

impl Validate for Resume {
    fn validate(&self) -> Result<(), BodyError> {
        check::json_safe("member_after", self.member_after)?;
        check::count("channels", self.channels.len(), RESUME_CHANNELS)?;
        check::unique("channels", self.channels.iter().map(|c| &c.channel_id))?;
        self.channels
            .iter()
            .try_for_each(|c| check::json_safe("channels", c.after))
    }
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
