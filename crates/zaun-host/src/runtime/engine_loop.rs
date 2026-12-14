//! The engine thread: the only owner of the [`Core`], fed by the transport reader, ticked on
//! the engine's deadline or at least once a second (ADR-0002).

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, never, select};
use zaun_community_engine::bot_policy::BotEffect;
use zaun_community_engine::clock::Clock;
use zaun_community_engine::transport::{Control, Effects, Inbound};

use super::Core;
use super::admin::AdminJob;
use crate::log::Logger;

/// The longest the engine goes without a tick, in milliseconds.
pub const TICK_MS: u64 = 1000;
/// How often the rate limiter's counts are logged (when anything was refused).
const RATE_REPORT_MS: u64 = 60_000;

/// One step's effects, and whether more input was already waiting when they were made: the
/// sender waits a moment for the effects of that input only then, so that the answers to
/// commands that arrived together share SimpleX messages without making a lone answer wait.
#[derive(Debug, Default)]
pub struct Burst {
    /// The effects.
    pub effects: Effects,
    /// Input was waiting for the engine when these went out.
    pub more: bool,
}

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

/// What the engine thread listens to.
pub struct Inputs {
    /// The transport reader (and local transports).
    pub inbound: Receiver<Inbound>,
    /// The sender thread's transfer reports.
    pub reports: Receiver<Inbound>,
    /// Fires (or closes) to stop.
    pub stop: Receiver<()>,
    /// Operator jobs and bot crash reports.
    pub admin: Receiver<AdminJob>,
    /// When the last member frame arrived (`silence.rs`), checked on every tick.
    pub silence: Arc<super::silence::Silence>,
}

/// Runs until `stop` fires or is dropped, the reader hangs up, or the sender goes away.
/// Internal-failure notes from the core go to the log after every step.
pub fn run<C: Core>(
    mut core: C,
    clock: &Arc<dyn Clock>,
    inputs: &Inputs,
    effects: &Sender<Burst>,
    log: Logger,
) {
    let Inputs {
        inbound,
        reports,
        stop,
        admin,
        silence,
    } = inputs;
    let mut last_tick = None;
    let mut next_report = clock.now_ms().saturating_add(RATE_REPORT_MS);
    let mut reports = reports.clone();
    let mut admin = admin.clone();
    loop {
        let wait = wait_ms(&core, clock.now_ms(), last_tick);
        let out = if wait == 0 {
            let now = clock.now_ms();
            last_tick = Some(now);
            log_silence(silence.check(), log);
            if now >= next_report {
                next_report = now.saturating_add(RATE_REPORT_MS);
                if let Some(line) = core.take_rate_report() {
                    log.info(format_args!("{line}"));
                }
            }
            core.tick()
        } else {
            select! {
                recv(stop) -> _ => {
                    // Pushes held for busy members go with the effects already made.
                    let held = core.flush_held();
                    if !held.is_empty() {
                        let _ = effects.send(Burst { effects: held, more: false });
                    }
                    return;
                }
                recv(inbound) -> msg => match msg {
                    Ok(input) => {
                        core.set_backlog(backlog(inbound.len()));
                        core.handle(input)
                    }
                    Err(_) => return,
                },
                recv(admin) -> msg => match msg {
                    Ok(job) => run_job(&mut core, job),
                    Err(_) => {
                        admin = never();
                        continue;
                    }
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
        if out.is_empty() {
            continue;
        }
        let more = !inbound.is_empty() || !reports.is_empty();
        if effects.send(Burst { effects: out, more }).is_err() {
            return;
        }
    }
}

/// How full the transport's input queue is, per mille: the host's load as the limiter sees
/// it (specification §12 load shedding).
fn backlog(queued: usize) -> u32 {
    let permille = queued.saturating_mul(1000) / super::INBOUND_CAPACITY.max(1);
    u32::try_from(permille).unwrap_or(u32::MAX)
}

fn log_silence(notice: Option<super::silence::Notice>, log: Logger) {
    match notice {
        Some(super::silence::Notice::Silent { for_ms }) => log.warn(format_args!(
            "no frame from any member for {} min. A quiet community looks the same, but if \
             members are online the host is not hearing them: look above for `another client \
             took a connection's queue` (simplex-client subscribes again after an END, up to 3 \
             times in 10 minutes) or `relays unreachable`. A restart subscribes every queue again",
            for_ms / 60_000
        )),
        Some(super::silence::Notice::Back) => {
            log.warn(format_args!("member frames arrive again"));
        }
        None => {}
    }
}

/// Runs one admin job; the operator gets the answer once the effects are queued.
fn run_job<C: Core>(core: &mut C, job: AdminJob) -> Effects {
    match job {
        AdminJob::Crashed(bot) => core.bot_crashed(bot),
        AdminJob::BotLogs(lines) => {
            core.bot_logs(&lines);
            Effects::default()
        }
        // The bot runtime is listening: start every hosted bot (ADR-0019), after starting
        // again those a host upgrade may have fixed (ADR-0021).
        AdminJob::LoadHosted => {
            let mut fx = core.revive_bots();
            fx.control.extend(
                core.hosted_bots()
                    .into_iter()
                    .map(|l| Control::Bot(BotEffect::Load(Box::new(l)))),
            );
            fx
        }
        AdminJob::Operator {
            community,
            op,
            reply,
        } => {
            let (answer, effects) = core.operator_bot(community, *op);
            let _ = reply.send(answer);
            effects
        }
        AdminJob::HostedCards { reply } => {
            let _ = reply.send(core.hosted_cards());
            Effects::default()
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
