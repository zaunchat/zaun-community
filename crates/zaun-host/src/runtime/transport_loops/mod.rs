//! The transport side: a reader thread turning client events into engine input and answering
//! address requests, and a sender thread performing the engine's effects in order.

mod files;
mod gate;
mod read;
mod refs;
mod send;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use gate::PQ_GRACE_FRAMES;
pub use read::{Limits, read};
pub(crate) use send::Out;
pub use send::send;
