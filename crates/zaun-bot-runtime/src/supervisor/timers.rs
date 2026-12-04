//! A bot instance's timers, owned by its supervisor thread.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use crate::state::TimerCmd;

/// Timers one bot may have at once; requests beyond it are dropped.
pub(crate) const TIMERS_MAX: usize = 1_000;

#[derive(Debug, Default)]
pub(crate) struct Timers {
    due: BTreeSet<(Instant, u64)>,
    meta: HashMap<u64, (Instant, Option<Duration>, String)>,
}

impl Timers {
    /// Applies requests made at `now`; returns how many were dropped over the cap.
    pub(crate) fn apply(&mut self, cmds: Vec<TimerCmd>, now: Instant) -> usize {
        let mut dropped = 0;
        for cmd in cmds {
            match cmd {
                TimerCmd::Add {
                    id,
                    after,
                    every,
                    tag,
                } => {
                    if self.meta.len() >= TIMERS_MAX {
                        dropped += 1;
                        continue;
                    }
                    let at = now + after;
                    self.due.insert((at, id));
                    self.meta.insert(id, (at, every, tag));
                }
                TimerCmd::Cancel(id) => {
                    if let Some((at, ..)) = self.meta.remove(&id) {
                        self.due.remove(&(at, id));
                    }
                }
            }
        }
        dropped
    }

    /// The next instant a timer fires.
    pub(crate) fn next_due(&self) -> Option<Instant> {
        self.due.first().map(|(at, _)| *at)
    }

    /// Removes and returns one timer due at `now` (id, tag); repeating timers are
    /// rescheduled.
    pub(crate) fn pop_due(&mut self, now: Instant) -> Option<(u64, String)> {
        let &(at, id) = self.due.first().filter(|(at, _)| *at <= now)?;
        self.due.remove(&(at, id));
        let (_, every, tag) = self.meta.remove(&id)?;
        if let Some(period) = every {
            let next = now + period;
            self.due.insert((next, id));
            self.meta.insert(id, (next, every, tag.clone()));
        }
        Some((id, tag))
    }

    /// Forgets every timer (the instance restarted; `init` schedules again).
    pub(crate) fn clear(&mut self) {
        self.due.clear();
        self.meta.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_repeat_and_cancel() {
        let t0 = crate::clock::now();
        let ms = Duration::from_millis;
        let mut t = Timers::default();
        t.apply(
            vec![
                TimerCmd::Add {
                    id: 1,
                    after: ms(10),
                    every: None,
                    tag: "once".into(),
                },
                TimerCmd::Add {
                    id: 2,
                    after: ms(5),
                    every: Some(ms(20)),
                    tag: "tick".into(),
                },
                TimerCmd::Add {
                    id: 3,
                    after: ms(1),
                    every: None,
                    tag: "gone".into(),
                },
                TimerCmd::Cancel(3),
            ],
            t0,
        );
        assert_eq!(t.next_due(), Some(t0 + ms(5)));
        assert_eq!(t.pop_due(t0 + ms(4)), None);
        assert_eq!(t.pop_due(t0 + ms(10)), Some((2, "tick".into())));
        assert_eq!(t.pop_due(t0 + ms(10)), Some((1, "once".into())));
        assert_eq!(t.pop_due(t0 + ms(10)), None);
        assert_eq!(t.next_due(), Some(t0 + ms(30)));
        t.clear();
        assert_eq!(t.next_due(), None);
    }
}
