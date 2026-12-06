//! The media thread of one stay: a str0m connection per other participant, the roster and
//! keys, and the frames in and out.
//!
//! str0m is sans-IO: every change to a connection is followed by draining its output until it
//! asks for a timeout. The thread waits on one channel for the network, the host's voice
//! events, the application's frames and the next timeout, whichever comes first.
//!
//! When the stay relays (the default), the thread first takes a TURN allocation, so a join
//! returns only once the relay works. Every connection then relays through an allocation of
//! its own, as a browser's does: the first connection takes the join's, each other one a new
//! allocation on the same server, from its own socket (or TCP connection), released when the
//! connection closes. A connection offers only its relayed address, so it offers or answers
//! once that is up, and every datagram leaves through [`Wire`](crate::relay::Wire) to the TURN server.
//!
//! One allocation for every connection runs out: a TURN server may serve only so many peer
//! addresses per allocation (Cloudflare's, about ten, drops the rest without a word), a
//! browser offers a relay candidate per TURN transport (five with Cloudflare's URLs), and
//! TURN cannot take a permission back. A stay that stays, like a hosted bot's, then went
//! silent for everyone who joined after the first two browsers.

mod driver;
mod input;
mod link;
mod spawn;
mod stranded;

pub(crate) use input::{ALLOCATE_WITHIN, Input, Start};
pub(crate) use spawn::spawn;
