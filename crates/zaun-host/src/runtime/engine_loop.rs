//! The engine thread: the only owner of the [`Core`], fed by the transport reader, ticked on
//! the engine's deadline or at least once a second (ADR-0002).

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, never, select};
use zaun_community_engine::clock::Clock;
use zaun_community_engine::transport::{Effects, Inbound};

use super::Core;
use crate::log::Logger;

/// The longest the engine goes without a tick, in milliseconds.
pub const TICK_MS: u64 = 1000;

/// Milliseconds until the next tick is due; 0 means now. The first tick runs at once. A
/// deadline the last tick already passed is ignored until the periodic tick, so an engine
/// that keeps reporting a stale deadline cannot spin this thread.
fn wait_ms(core: &impl Core, now: u64, last_tick: Option<u64>) -> u64 {
    let Some(last) = last_tick else { return 0 };
    if now < last {
        // The wall clock stepped back: tick now rather than wait for it to catch up.
        return 0;
    }
    let periodic = last.saturating_add(TICK_MS);
    let due = match core.next_deadline_ms() {
        Some(deadline) if deadline > last => deadline.min(periodic),
        _ => periodic,
    };
    due.saturating_sub(now)
}

/// Runs until `stop` fires or is dropped, the reader hangs up, or the sender goes away.
/// Internal-failure notes from the core go to the log after every step.
pub fn run<C: Core>(
    mut core: C,
    clock: &Arc<dyn Clock>,
    inbound: &Receiver<Inbound>,
    reports: &Receiver<Inbound>,
    stop: &Receiver<()>,
    effects: &Sender<Effects>,
    log: Logger,
) {
    let mut last_tick = None;
    let mut reports = reports.clone();
    loop {
        let wait = wait_ms(&core, clock.now_ms(), last_tick);
        let out = if wait == 0 {
            last_tick = Some(clock.now_ms());
            core.tick()
        } else {
            select! {
                recv(stop) -> _ => return,
                recv(inbound) -> msg => match msg {
                    Ok(input) => core.handle(input),
                    Err(_) => return,
                },
                recv(reports) -> msg => match msg {
                    Ok(input) => core.handle(input),
                    // The sender thread is gone; stop listening to it.
                    Err(_) => {
                        reports = never();
                        continue;
                    }
                },
                default(Duration::from_millis(wait)) => continue,
            }
        };
        for note in core.take_diagnostics() {
            log.warn(format_args!("engine: {note}"));
        }
        if !out.is_empty() && effects.send(out).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Deadline(Option<u64>);

    impl Core for Deadline {
        fn handle(&mut self, _: Inbound) -> Effects {
            Effects::default()
        }
        fn tick(&mut self) -> Effects {
            Effects::default()
        }
        fn next_deadline_ms(&self) -> Option<u64> {
            self.0
        }
    }

    #[test]
    fn ticks_follow_the_deadline_the_period_and_the_clock() {
        assert_eq!(
            wait_ms(&Deadline(None), 5_000, None),
            0,
            "first tick at once"
        );
        assert_eq!(wait_ms(&Deadline(None), 5_200, Some(5_000)), 800);
        assert_eq!(wait_ms(&Deadline(Some(5_300)), 5_200, Some(5_000)), 100);
        assert_eq!(wait_ms(&Deadline(Some(5_100)), 5_200, Some(5_000)), 0);
        assert_eq!(wait_ms(&Deadline(Some(9_000)), 5_200, Some(5_000)), 800);
        // A deadline the last tick already passed is not retried until the period.
        assert_eq!(wait_ms(&Deadline(Some(4_000)), 5_200, Some(5_000)), 800);
        // The clock stepped back: tick at once.
        assert_eq!(wait_ms(&Deadline(None), 4_000, Some(5_000)), 0);
    }
}
