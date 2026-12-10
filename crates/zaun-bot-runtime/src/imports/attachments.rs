//! `zaun:bot/attachments` (1.1.0) → `attachment.download` on the bot's connection (the engine
//! checks the history rules, and for a bot without `message_content` that the message
//! concerns it), then the host's stored copy (specification §8.5).

use crate::prelude::*;

use crate::bindings::zaun::bot::attachments::Host;
use crate::link::{host_error, parse_error};

/// The largest file `download` returns whole, bytes.
pub(crate) const WHOLE_MAX: u64 = 16 << 20;
/// The most one `read` returns, bytes.
pub(crate) const READ_MAX: u32 = 4 << 20;

impl State {
    fn file(
        &self,
        channel_id: &str,
        attachment_id: &str,
        offset: u64,
        max: u64,
    ) -> Result<(u64, Vec<u8>), HostError> {
        let start = crate::clock::now();
        let r = self
            .link
            .download(channel_id, attachment_id, offset, max)
            .map_err(|e| parse_error(&e));
        self.waited_since(start);
        r
    }
}

impl Host for State {
    fn download(
        &mut self,
        channel_id: String,
        attachment_id: String,
    ) -> Result<Vec<u8>, HostError> {
        let (size, bytes) = self.file(&channel_id, &attachment_id, 0, WHOLE_MAX)?;
        if size > WHOLE_MAX {
            return Err(host_error("PAYLOAD_TOO_LARGE", Some("attachment")));
        }
        Ok(bytes)
    }

    fn read(
        &mut self,
        channel_id: String,
        attachment_id: String,
        offset: u64,
        length: u32,
    ) -> Result<Vec<u8>, HostError> {
        if length == 0 || length > READ_MAX {
            return Err(host_error("BAD_REQUEST", Some("length")));
        }
        let (_, bytes) = self.file(&channel_id, &attachment_id, offset, u64::from(length))?;
        Ok(bytes)
    }
}
