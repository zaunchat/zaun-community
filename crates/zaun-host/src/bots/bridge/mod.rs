//! The bridge thread: engine output for `bot:` connections, bots' calls, runtime reports.

mod engine_out;
mod events;
mod load;
mod presence;
mod reports;
mod requests;
mod thread;
mod watch;

pub(super) use thread::Bridge;
