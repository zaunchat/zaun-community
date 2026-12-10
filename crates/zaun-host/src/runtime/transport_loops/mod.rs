//! The transport side: a reader thread turning client events into engine input and answering
//! address requests, and a sender thread performing the engine's effects in order.

mod files;
mod gate;
#[cfg(test)]
mod image_tests;
mod lanes;
mod read;
mod refs;
mod relay;
#[cfg(test)]
mod relay_tests;
mod send;
#[cfg(test)]
mod tests;

pub use read::{Limits, read};
pub(crate) use send::Out;
pub use send::send;
