//! When a hosted bot's stay ends without anyone asking, the voice thread joins the same
//! channel again, keeping the player (it pauses meanwhile and resumes where it was). Which
//! ends are rejoined, the backoff between attempts and when to give up are decided here,
//! without I/O; `worker/rejoin.rs` carries them out.
//!
//! Rejoined: the relay or the media went away (`Ended` without a reason: the relay ended
//! the allocation, the stay was stranded, the host connection went), and `disconnected`
//! (the engine saw the joining connection close or no longer bind the bot). Never rejoined:
//! the bot left or joined elsewhere (`left`), a moderator disconnected it (`disconnect`), or
//! it lost access (`access`: kicked, `CONNECT` revoked, the channel deleted). A moderator's
//! move (`moved`) joins the channel it names at once, keeping the player and its queue.
//!
//! Attempts wait 1, 2, 4, 8 and 16 s; after [`ATTEMPTS`](recovery::ATTEMPTS) the bot hears `ended` as before.
//! A rejoined stay that ends again within [`STABLE_MS`](recovery::STABLE_MS) continues the count, so a stay that
//! keeps failing right after joining gives up too. A refusal by the engine other than a
//! transient one (`BUSY`, `RATE_LIMITED`, `INTERNAL`, no answer) gives up at once.

mod recovery;
#[cfg(test)]
mod tests;

pub(super) use recovery::{Recovery, changes, recoverable, transient};
