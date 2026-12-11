//! The distributor (specification §10.4–10.5, ADR-0007, ADR-0009): pending outbox rows in
//! `event_id` order are queued for their recipients' connections, then framed into `events`
//! batches within each member's in-flight window.
//!
//! Recipients: for a channel-stream event, every pushable connection of the community whose
//! member is admitted, can view the channel now and whose floor is below the event; for a
//! member-stream event, the `member_stream` rows. Only active, unstalled, negotiated
//! sessions get pushes; everyone else catches up with `sync.resume`, and a session left out
//! is told so when it next speaks (`Flow::missed`, `sync.resume_hint`). A row is `done` once
//! handed to the connection queues: the event itself stays in its stream, which is where a
//! member who missed it reads it (`sync.*`).

mod cache;
mod flush;
mod members;
pub(crate) mod named;
mod outbox;
mod recipients;
pub(crate) mod strip;
mod tier;

pub(crate) use flush::flush;
pub use outbox::Pushes;
