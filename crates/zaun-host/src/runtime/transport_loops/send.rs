//! The sender thread: the engine's effects performed in order, gathered per connection.

use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use zaun_community_engine::transport::{Control, Effects, Inbound};

use super::files::file_control;
use super::refs::{by_friend, friend_id};
use crate::files::Files;
use crate::log::Logger;
use crate::runtime::local::LocalRoute;
use crate::transport::Port;

/// How long the sender waits for more effects after one, so that the frames the engine makes
/// for one connection in a burst (the answers to commands that arrived together) share SimpleX
/// messages (specification §5.4: never more than 100 ms in all).
const GATHER: Duration = Duration::from_millis(3);
/// The most effects one round waits for: 16 × 3 ms stays under the 100 ms of §5.4.
const GATHER_ROUNDS: usize = 16;

/// Where the sender thread performs effects: SimpleX for numeric refs, the local route for
/// `bot:` refs.
pub(crate) struct Out<'a, P> {
    /// The SimpleX client.
    pub(crate) port: &'a P,
    /// The attachment folder.
    pub(crate) files: &'a Files,
    /// Hosted bots' connections (ADR-0019).
    pub(crate) route: &'a LocalRoute,
}

impl<P> Out<'_, P> {
    /// Hands `batch`'s local items to the route at once, so a bot never waits for the
    /// SimpleX gather; whether anything is left for SimpleX.
    fn local_first(&self, batch: &mut Effects, log: Logger) -> bool {
        let dropped = self.route.take_local(batch);
        if dropped > 0 {
            log.debug(format_args!(
                "{dropped} local item(s) dropped: no bot runtime"
            ));
        }
        !batch.is_empty()
    }
}

/// Performs effects until the engine thread hangs up: texts first, then controls, in order.
pub fn send<P: Port>(
    effects: &Receiver<Effects>,
    out: &Out<'_, P>,
    inbound: &Sender<Inbound>,
    log: Logger,
) {
    let (port, files) = (out.port, out.files);
    while let Ok(mut first) = effects.recv() {
        if !out.local_first(&mut first, log) {
            continue;
        }
        let mut round = vec![first];
        // Bounded by count, not a clock: at most GATHER_ROUNDS waits of GATHER each.
        for _ in 0..GATHER_ROUNDS {
            match effects.recv_timeout(GATHER) {
                Ok(mut more) => {
                    if out.local_first(&mut more, log) {
                        round.push(more);
                    }
                }
                Err(_) => break,
            }
        }
        let sends = round.iter_mut().flat_map(|b| std::mem::take(&mut b.send));
        for (friend, texts) in by_friend(sends, log) {
            let bytes: usize = texts.iter().map(String::len).sum();
            match port.send_many(friend, &texts) {
                Ok(handle) => log.debug(format_args!(
                    "connection {friend}: {} frames, {bytes} bytes out as send {handle}",
                    texts.len()
                )),
                Err(e) => log.warn(format_args!("connection {friend}: send failed: {e}")),
            }
        }
        for control in round.into_iter().flat_map(|b| b.control) {
            match control {
                Control::Close(to) => match friend_id(&to) {
                    Some(friend) => {
                        log.debug(format_args!("closing connection {friend}"));
                        if let Err(e) = port.remove(friend) {
                            log.warn(format_args!("connection {friend}: close failed: {e}"));
                        }
                    }
                    None => log.warn(format_args!("cannot close a non-SimpleX connection")),
                },
                other => file_control(other, port, files, inbound, log),
            }
        }
    }
}
