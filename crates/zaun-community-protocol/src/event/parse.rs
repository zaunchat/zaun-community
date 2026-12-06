//! [`Event::parse`]: decoding a received event body, unknown types included (§9.4).

use super::{BULK_DELETE_MAX, Event};
use crate::command::BodyError;
use crate::command::object::Stream;

/// The result of decoding an event: known, or an unknown `type` that the client ignores
/// while still advancing the stream's cursor by its `sequence` (§9.4). Events in reserved
/// namespaces (§13) are unknown too.
// `Unknown` is rare and carries nothing; boxing every known event would cost more.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    /// A catalogue event.
    Known(Event),
    /// Not in the v1 catalogue: ignore.
    Unknown,
}

impl Event {
    /// Decodes an event body. Unknown types are [`Parsed::Unknown`], never an error.
    ///
    /// # Errors
    /// A known event whose body is malformed, or a `messages.bulk_deleted` above 1 000 ids.
    pub fn parse(type_: &str, body: &str) -> Result<Parsed, BodyError> {
        let Some(event) = Self::decode(type_, body)? else {
            return Ok(Parsed::Unknown);
        };
        if let Self::MessagesBulkDeleted(b) = &event {
            crate::command::check::count("message_ids", b.message_ids.len(), BULK_DELETE_MAX)?;
        }
        Ok(Parsed::Known(event))
    }

    /// The primary stream (§9.2): the first of [`Event::streams`].
    #[must_use]
    pub const fn stream(&self) -> Stream {
        match self.streams() {
            [first, ..] => *first,
            [] => Stream::Live,
        }
    }
}
