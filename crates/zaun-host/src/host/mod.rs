//! [`Host`]: the engine over SimpleX, for the daemon and for "host from my device"
//! (ADR-0012), and the [`HostConfig`] it starts from.

mod bots;
mod config;
mod engine;
mod running;
mod serve;
mod servers;
mod start;
#[cfg(test)]
mod tests;

pub use config::{DEFAULT_DISPLAY_NAME, HostConfig};
pub use running::HostCloser;
pub use start::Host;
