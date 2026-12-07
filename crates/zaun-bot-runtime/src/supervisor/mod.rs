//! One thread per bot: a bounded input queue (and one for review items, served first), one
//! export call at a time, timers, restart with backoff after a trap, and disabling after 5
//! traps in 10 minutes.

mod busy;
mod message;
mod review;
mod run;
mod timers;
pub(crate) mod watchdog;

pub(crate) use message::Msg;
pub(crate) use run::run;
pub(crate) use watchdog::Watch;
