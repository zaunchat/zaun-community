//! In-memory per-connection state (`ConnState`) and the table of open connections.
//!
//! The binding is also persisted in `connections` so it survives a restart; reassembly,
//! the negotiated version, the challenge, unbound idempotency records and flow control are
//! not (`schema.md`).

mod digest;
mod flow;
mod fragments;
mod state;
mod table;
mod timers;
mod touched;

pub use digest::{DIGEST_MIN_MS, Digest, Mark, Marked, Viewing, digest_ms};
pub use flow::{
    ACK_OVERDUE_MS, ACTIVE_MS, BUSY_GAP_MS, Flow, HINT_AGAIN_MS, HOLD_MAX_MS, HOLD_MIN_MS, LOST_MS,
    OWED_MAX, PERSIST_ACK_MS, QUEUE_MAX, Queued, SIGNALS_UNACKED_MAX, STALL_MS,
};
pub use fragments::{UNBOUND_BUFFERED, UNBOUND_FRAME, unbound_reassembler};
pub use state::{
    ANSWERED_MAX, Answered, CHALLENGE_MS, ConnState, IssuedHello, PQ_WAIT_MS, REPEAT_QUIET_MS,
    UNBOUND_RECORDS, UnboundRecord,
};
pub use table::ConnTable;
