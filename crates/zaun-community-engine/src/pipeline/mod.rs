//! The command pipeline for one connection: framing (§5) → envelope (§7) → the transaction
//! of `step.rs` → connection changes → the framed response.

mod ack;
mod apply;
mod guard;
mod idem;
mod inbound;
mod limits;
mod outcome;
mod pq;
mod reply;
mod send;
mod signal_push;
mod signals;
mod step;
mod voice;

pub(crate) use apply::frame;
pub(crate) use guard::Guard;
pub(crate) use outcome::{Reply, error_reply};
pub(crate) use signal_push::presence_live;
