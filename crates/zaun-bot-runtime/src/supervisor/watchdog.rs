//! Auto-defer (ADR-0019 §5, specification §8.14): an interaction the bot has not answered
//! 2.5 s after it reached the runtime is answered with a deferred response, so it does not
//! fail at 3 s. The clock starts when the host hands the interaction over
//! ([`Runtime::deliver`](crate::Runtime::deliver)), which it does as the engine creates it,
//! not when the handler starts: one queued behind a slow call is deferred while it waits, and
//! its handler then finds it deferred.
//!
//! A command or modal submit gets an ephemeral `DEFERRED_CHANNEL_MESSAGE_WITH_SOURCE` (5,
//! `EPHEMERAL`), a component click `DEFERRED_UPDATE_MESSAGE` (6, nothing visible): the
//! runtime cannot know whether the bot's answer is private, so it never shows anything in the
//! channel on the bot's behalf (`imports/interactions.rs` routes the late answer).
//! Autocomplete is never deferred.

use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use serde_json::{Value, json};

use crate::link::{HostLink, call};
use crate::report::RuntimeReport;
use crate::state::{Guard, Guards};

/// How long an interaction may wait for its answer before the runtime defers for it.
pub(crate) const AUTO_DEFER: Duration = Duration::from_millis(2_500);

/// Commands for the watchdog thread.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Watch {
    /// An interaction arrived: look at the deadlines again.
    Wake,
    /// The bot's thread is ending.
    Stop,
}

/// Starts the clock of interaction `v` (the `interaction.created` body) that reached the
/// runtime at `at`, unless it is an autocomplete or already known. Returns its id when it is
/// watched.
pub(crate) fn arrive(guards: &Guards, v: &Value, at: Instant) -> Option<String> {
    let kind = v.get("type").and_then(Value::as_u64)?;
    let id = v.get("interaction_id").and_then(Value::as_str)?;
    if kind == 4 {
        return None;
    }
    let mut all = guards.map.lock().ok()?;
    all.entry(id.to_owned()).or_insert(Guard {
        component: kind == 3,
        responded: false,
        deferred: false,
        due: at + AUTO_DEFER,
    });
    Some(id.to_owned())
}

/// The bot is done with interaction `id` (its handler returned, or it was never queued).
pub(crate) fn done(guards: &Guards, id: &str) {
    if let Ok(mut all) = guards.map.lock() {
        all.remove(id);
    }
}

/// What the watchdog needs.
pub(crate) struct Watchdog<'a> {
    pub(crate) guards: &'a Guards,
    pub(crate) link: &'a dyn HostLink,
    pub(crate) reports: &'a Sender<RuntimeReport>,
    pub(crate) bot_id: &'a str,
}

/// Runs until [`Watch::Stop`] or every sender is gone.
pub(crate) fn run(rx: &Receiver<Watch>, w: &Watchdog<'_>) {
    loop {
        let next = w
            .guards
            .map
            .lock()
            .ok()
            .and_then(|all| all.values().filter(|g| !g.responded).map(|g| g.due).min());
        let got = match next {
            Some(at) => rx.recv_timeout(at.saturating_duration_since(crate::clock::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match got {
            Ok(Watch::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Watch::Wake) | Err(RecvTimeoutError::Timeout) => w.defer_due(),
        }
    }
}

impl Watchdog<'_> {
    /// Defers every interaction past its deadline that nobody answered. `answering` is held
    /// across the calls, so the bot's own answer cannot cross one; the map is locked only
    /// to read and mark, so a delivery never waits for the engine.
    fn defer_due(&self) {
        let Ok(_answering) = self.guards.answering.lock() else {
            return;
        };
        let now = crate::clock::now();
        let due: Vec<(String, bool)> = match self.guards.map.lock() {
            Ok(all) => all
                .iter()
                .filter(|(_, g)| !g.responded && g.due <= now)
                .map(|(id, g)| (id.clone(), g.component))
                .collect(),
            Err(_) => return,
        };
        for (id, component) in due {
            // Gone meanwhile: its handler returned, or the bot unloaded and dropped it.
            let still = self
                .guards
                .map
                .lock()
                .is_ok_and(|all| all.get(&id).is_some_and(|g| !g.responded));
            if !still {
                continue;
            }
            let body = if component {
                json!({ "interaction_id": id, "type": 6 })
            } else {
                json!({ "interaction_id": id, "type": 5, "data": { "flags": 64 } })
            };
            let deferred = call(self.link, "interaction.respond", None, &body).is_ok();
            // Refused: it was answered or failed meanwhile; either way it is not tried again.
            if let Ok(mut all) = self.guards.map.lock()
                && let Some(g) = all.get_mut(&id)
            {
                g.responded = true;
                g.deferred = deferred;
            }
            if deferred {
                let _ = self.reports.try_send(RuntimeReport::AutoDeferred {
                    bot_id: self.bot_id.to_owned(),
                    interaction_id: id,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
