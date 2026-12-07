//! The bridge thread: engine output for `bot:` connections, bots' calls, runtime reports,
//! and posts held for review bots.

mod engine_out;
mod events;
mod load;
mod presence;
mod reports;
mod requests;
mod review;
mod thread;
mod watch;

pub(super) use thread::Bridge;
