//! The daily registry update check (`[bots] allow_update_checks`, off by default): once a
//! day at a minute picked at random when the host starts, it fetches each registry's catalog
//! and reports updates, advisories, yanks and revoked keys to the log. With
//! `auto_update = "within-grants"` it applies the updates the rules allow.

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, Sender, bounded};
use zaun_community_engine::clock::Clock;

use super::EngineBotControl;
use crate::error::HostError;
use crate::log::Logger;

const DAY_MS: u64 = 86_400_000;
const MINUTE_MS: u64 = 60_000;

/// How long from `now_ms` until the next `minute` of the day (UTC), at least a minute.
#[must_use]
pub fn until_next(now_ms: u64, minute: u64) -> Duration {
    let at = (minute % 1440) * MINUTE_MS;
    let today = now_ms % DAY_MS;
    let wait = if at > today + MINUTE_MS {
        at - today
    } else {
        DAY_MS - today + at
    };
    Duration::from_millis(wait)
}

/// The running check; dropping it stops the thread.
#[derive(Debug)]
pub struct UpdateChecks {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl UpdateChecks {
    /// Starts the daily check on its own thread.
    ///
    /// # Errors
    /// [`HostError::Thread`].
    pub fn start(
        control: Arc<EngineBotControl>,
        auto: bool,
        clock: Arc<dyn Clock>,
        log: Logger,
    ) -> Result<Self, HostError> {
        let mut seed = [0u8; 2];
        let _ = getrandom::fill(&mut seed);
        let minute = u64::from(u16::from_le_bytes(seed)) % 1440;
        log.info(format_args!(
            "registry update checks on, daily at {:02}:{:02} UTC{}",
            minute / 60,
            minute % 60,
            if auto {
                ", applying updates within grants"
            } else {
                ""
            }
        ));
        let (stop, stopped) = bounded::<()>(1);
        let thread = std::thread::Builder::new()
            .name("zaun-update-checks".to_owned())
            .spawn(move || {
                let mut submitted = Vec::new();
                // A stop message or a dropped sender ends the loop.
                while let Err(RecvTimeoutError::Timeout) =
                    stopped.recv_timeout(until_next(clock.now_ms(), minute))
                {
                    control.update_round(auto, &mut submitted, log);
                }
            })
            .map_err(HostError::Thread)?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for UpdateChecks {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_check_is_at_the_minute_within_a_day() {
        // 00:00 → 00:10.
        assert_eq!(until_next(0, 10), Duration::from_millis(10 * MINUTE_MS));
        // 12:00 → 11:00 the next day.
        let noon = 12 * 60 * MINUTE_MS;
        assert_eq!(
            until_next(noon, 11 * 60),
            Duration::from_millis(23 * 60 * MINUTE_MS)
        );
        // At the minute itself: the next day, never at once.
        assert_eq!(until_next(noon, 12 * 60), Duration::from_millis(DAY_MS));
        for minute in [0, 1, 719, 1439] {
            let d = until_next(5 * DAY_MS + 1234, minute);
            assert!(
                d >= Duration::from_millis(MINUTE_MS)
                    && d <= Duration::from_millis(DAY_MS + MINUTE_MS)
            );
        }
    }
}
