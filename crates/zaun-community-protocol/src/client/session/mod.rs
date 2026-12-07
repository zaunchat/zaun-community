//! One connection to one host (§6): state, outbound queue and accessors.

mod catch_up;
mod connection;
mod incarnation;
mod lost;
mod outbound;
mod prepared;
mod receive;
mod respond;
mod state;
mod stats;
mod submit;
mod sync;
mod timers;
mod transport;
mod view;
mod welcome;

pub use connection::Session;
pub use lost::REHELLO_SPREAD_MS;
pub use respond::INTERNAL_TRIES;
pub use state::{ACK_LINGER_MS, KEEP_ALIVE_MS, RESUME_AFTER_SILENCE_MS, SessionState};
pub use stats::SessionStats;
