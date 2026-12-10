//! The sender thread: the engine's effects performed in order, gathered per connection.

use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, never, select, tick};
use zaun_community_engine::transport::{Control, Effects, Inbound};

use super::files::file_control;
use super::lanes::Lanes;
use super::refs::{by_friend, friend_id};
use crate::prelude::*;
use crate::runtime::engine_loop::Burst;
use crate::runtime::local::LocalRoute;

/// How long the sender waits for more effects after one made while more input was waiting
/// ([`Burst::more`]), so that the frames the engine makes for one connection in a burst (the
/// answers to commands that arrived together) share SimpleX messages (specification §5.4:
/// never more than 100 ms in all). Effects made with nothing more waiting go at once.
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
    /// The sends the relay took or the client gave up on, by handle, from the reader
    /// ([`Lanes`]); `None` when the port does not report them.
    pub(crate) done: Option<&'a Receiver<u64>>,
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

/// How often held frames are checked for a message whose answer never came ([`Lanes`]).
const LANE_TICK: Duration = Duration::from_secs(1);

/// Performs effects until the engine thread hangs up: texts first, then controls, in order.
/// A connection's texts wait while its last message is on its way, and go together with the
/// next ([`Lanes`]).
pub fn send<P: Port>(
    effects: &Receiver<Burst>,
    out: &Out<'_, P>,
    inbound: &Sender<Inbound>,
    log: Logger,
) {
    let (port, files) = (out.port, out.files);
    let done = out.done.cloned().unwrap_or_else(never);
    let ticks = if out.done.is_some() {
        tick(LANE_TICK)
    } else {
        never()
    };
    let mut lanes = Lanes::new(out.done.is_some() && port.reports_sent());
    loop {
        let first = select! {
            recv(effects) -> batch => match batch {
                Ok(batch) => batch,
                Err(_) => return,
            },
            recv(done) -> handle => {
                if let Ok(handle) = handle
                    && let Some((friend, texts)) = lanes.done(handle)
                {
                    put(port, &mut lanes, friend, texts, log);
                }
                continue;
            },
            recv(ticks) -> _ => {
                for (friend, texts) in lanes.tick() {
                    put(port, &mut lanes, friend, texts, log);
                }
                continue;
            },
        };
        let mut waiting = first.more;
        let mut round = Vec::new();
        let mut first = first.effects;
        if out.local_first(&mut first, log) {
            round.push(first);
        }
        // Bounded by count, not a clock: at most GATHER_ROUNDS waits of GATHER each, and none
        // once the engine had nothing more waiting. What is queued already joins anyway.
        for _ in 0..GATHER_ROUNDS {
            let next = if waiting {
                effects.recv_timeout(GATHER).ok()
            } else {
                effects.try_recv().ok()
            };
            let Some(next) = next else { break };
            waiting = next.more;
            let mut more = next.effects;
            if out.local_first(&mut more, log) {
                round.push(more);
            }
        }
        if round.is_empty() {
            continue;
        }
        let sends = round.iter_mut().flat_map(|b| std::mem::take(&mut b.send));
        for (friend, texts) in by_friend(sends, log) {
            if let Some(texts) = lanes.offer(friend, texts) {
                put(port, &mut lanes, friend, texts, log);
            }
        }
        for control in round.into_iter().flat_map(|b| b.control) {
            match control {
                Control::Close(to) => match friend_id(&to) {
                    Some(friend) => {
                        // What it held goes first: a close comes after the sends before it.
                        if let Some(texts) = lanes.close(friend) {
                            put(port, &mut lanes, friend, texts, log);
                            lanes.close(friend);
                        }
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

/// Hands `texts` to the client for `friend` as one send, which its connection then waits for.
fn put<P: Port>(port: &P, lanes: &mut Lanes, friend: i64, texts: Vec<String>, log: Logger) {
    let bytes: usize = texts.iter().map(String::len).sum();
    match port.send_many(friend, &texts) {
        Ok(handle) => {
            lanes.sent(friend, handle);
            log.debug(format_args!(
                "connection {friend}: {} frames, {bytes} bytes out as send {handle}",
                texts.len()
            ));
        }
        Err(e) => log.warn(format_args!("connection {friend}: send failed: {e}")),
    }
}
