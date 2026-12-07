//! The host's side of the transport seam: what the SimpleX client reports, reduced to the few
//! events the engine cares about, and the few actions the host takes on the client.
//!
//! [`SimplexTransport`] implements both over `simplex_client::Client`. Tests drive the same
//! runtime with a fake [`Port`] and a plain iterator of [`TransportEvent`]s, because
//! `simplex_client::Event` values cannot be built outside that crate.
//!
//! # What the transport guarantees (ADR-0003, ADR-0017)
//!
//! - Frames travel as application data ([`wire`]): neither side keeps a chat item for them.
//!   A text from an ordinary SimpleX user is still kept by the client as a chat item, but it
//!   never reaches the engine.
//! - Every connection the engine hears of has the post-quantum ratchet on in both directions
//!   (`Friend.pq`, as negotiated). The reader closes any other and drops its frames.
//! - Delivery to the engine is at-least-once from the relay but not guaranteed end to end:
//!   the client's event queue holds 1024 events and drops the oldest when full. The protocol's
//!   request ids and cursors repair both.
//! - Attachment bytes travel as ordinary SimpleX files (XFTP) on the same connections, with
//!   the caption `zaun-attachment:<id>`. The host receives only files the engine asked for
//!   and keeps them under `<simplex dir>/zaun-attachments/` ([`files`](crate::files)).
//! - Address requests are answered by the host (the connection cap), not by the client's
//!   auto-accept; the client keeps at most 50 pending requests and rejects the oldest.

mod classify;
mod error;
mod event;
mod port;
mod relay_fetch;
mod simplex;
pub mod wire;

pub use classify::classify;
pub use error::{ReceiveError, TransportError};
pub use event::{TransportEvent, UploadEnd};
pub use port::{FetchDone, Port};
pub use simplex::SimplexTransport;
