//! Auto-defer (ADR-0019 §5): if `on-interaction` is still running 2.5 s after the call
//! began, answer the interaction with a deferred response so it does not fail at 3 s.
//! A command or modal submit gets an ephemeral `DEFERRED_CHANNEL_MESSAGE_WITH_SOURCE` (5,
//! `EPHEMERAL`), a component click `DEFERRED_UPDATE_MESSAGE` (6, nothing visible): the
//! runtime cannot know whether the bot's answer is private, so it never shows anything in the
//! channel on the bot's behalf (`imports/interactions.rs` routes the late answer).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use serde_json::json;

use crate::link::{HostLink, call};
use crate::report::RuntimeReport;
use crate::state::Guard;

/// How long a handler may run before the runtime defers for it.
pub(crate) const AUTO_DEFER: Duration = Duration::from_millis(2_500);

/// Commands for the watchdog thread.
#[derive(Debug)]
pub(crate) enum Watch {
    /// A call for this interaction started; defer at the instant unless disarmed.
    Arm(Instant),
    /// The call returned.
    Disarm,
}

/// Runs until `rx` closes.
pub(crate) fn run(
    rx: &Receiver<Watch>,
    guard: &Arc<Mutex<Option<Guard>>>,
    link: &Arc<dyn HostLink>,
    reports: &Sender<RuntimeReport>,
    bot_id: &str,
) {
    while let Ok(msg) = rx.recv() {
        let Watch::Arm(at) = msg else { continue };
        let wait = at.saturating_duration_since(crate::clock::now());
        match rx.recv_timeout(wait) {
            Ok(_) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let Ok(mut current) = guard.lock() else {
            return;
        };
        let Some(g) = current.as_mut().filter(|g| !g.responded) else {
            continue;
        };
        let body = if g.component {
            json!({ "interaction_id": g.id, "type": 6 })
        } else {
            json!({ "interaction_id": g.id, "type": 5, "data": { "flags": 64 } })
        };
        if call(link.as_ref(), "interaction.respond", None, &body).is_ok() {
            g.responded = true;
            g.deferred = true;
            let _ = reports.try_send(RuntimeReport::AutoDeferred {
                bot_id: bot_id.to_owned(),
                interaction_id: g.id.clone(),
            });
        }
        drop(current);
        // Wait for this call's disarm before arming again.
        while let Ok(m) = rx.recv() {
            if matches!(m, Watch::Disarm) {
                break;
            }
        }
    }
}
