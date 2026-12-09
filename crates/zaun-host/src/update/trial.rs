//! The first start after a swap (ADR-0021 §5): a trial that ends healthy, or rolls back to
//! the old binary and databases and starts that instead.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use zaun_community_engine::clock::Clock;

use super::UpdateError;
use super::state::{self, Outcome, OutcomeKind, Paths, Pending, Phase};
use super::swap;
use super::version::Version;
use crate::layout::Layout;
use crate::log::Logger;

/// What a start finds.
#[derive(Debug)]
pub enum Start {
    /// No update in progress: start as usual.
    Normal,
    /// The new version's trial: start, then say how it went.
    Trial(Trial),
    /// The update failed and the old version is back in place: start that binary (its path).
    RolledBack(PathBuf),
}

/// An update's trial in progress.
pub struct Trial {
    layout: Layout,
    pending: Pending,
    clock: Arc<dyn Clock>,
    log: Logger,
    watchdog: Option<Sender<()>>,
}

impl std::fmt::Debug for Trial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trial")
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

/// Reads `pending.json` at a start of `current`, before anything is opened.
///
/// - none: [`Start::Normal`];
/// - phase `swapped`, and `current` is its `to`: it becomes `trial` ([`Start::Trial`]);
/// - phase `trial` or `failed` (the trial died, or its watchdog fired): rolled back now
///   ([`Start::RolledBack`]);
/// - `current` is its `from`: the swap never happened (or was undone by hand): forgotten.
///
/// # Errors
/// [`UpdateError`] when the state cannot be read or a rollback fails.
pub fn on_start(
    layout: &Layout,
    current: Version,
    clock: Arc<dyn Clock>,
    log: Logger,
) -> Result<Start, UpdateError> {
    let paths = Paths::new(layout);
    let Some(mut pending) = state::read::<Pending>(&paths.pending())? else {
        return Ok(Start::Normal);
    };
    let current = current.to_string();
    if current != pending.to {
        log.warn(format_args!(
            "update: pending.json is for {} → {}, but {current} is starting; forgetting it",
            pending.from, pending.to
        ));
        state::remove(&paths.pending())?;
        return Ok(Start::Normal);
    }
    match pending.phase {
        Phase::Swapped => {
            pending.phase = Phase::Trial;
            state::write(&paths.pending(), &pending)?;
            log.info(format_args!(
                "update: {} → {}: first start; rolls back unless healthy",
                pending.from, pending.to
            ));
            Ok(Start::Trial(Trial {
                layout: layout.clone(),
                pending,
                clock,
                log,
                watchdog: None,
            }))
        }
        Phase::Trial | Phase::Failed => {
            let why = if pending.detail.is_empty() {
                "the new version stopped before it was healthy".to_owned()
            } else {
                pending.detail.clone()
            };
            let exe = roll_back(layout, &pending, &why, clock.now_ms(), log)?;
            Ok(Start::RolledBack(exe))
        }
    }
}

fn roll_back(
    layout: &Layout,
    pending: &Pending,
    why: &str,
    now_ms: u64,
    log: Logger,
) -> Result<PathBuf, UpdateError> {
    log.error(format_args!(
        "update: {} → {} failed ({why}); rolling back to {}",
        pending.from, pending.to, pending.from
    ));
    let exe = swap::roll_back(layout, OutcomeKind::RolledBack, why, false, now_ms)?;
    log.warn(format_args!(
        "update: rolled back to {}; {} is skipped until a newer release",
        pending.from, pending.to
    ));
    Ok(exe)
}

impl Trial {
    /// The version being tried.
    #[must_use]
    pub fn to(&self) -> &str {
        &self.pending.to
    }

    /// Starts the watchdog: unless [`Trial::healthy`] or [`Trial::failed`] comes within
    /// `limit`, it marks the trial failed and calls `restart` (production: `exec` this binary
    /// again, whose start then rolls back).
    ///
    /// # Errors
    /// [`UpdateError::Io`] when the thread cannot start.
    pub fn watch(
        &mut self,
        limit: Duration,
        restart: impl FnOnce() + Send + 'static,
    ) -> Result<(), UpdateError> {
        let (tx, rx) = bounded::<()>(1);
        let paths = Paths::new(&self.layout);
        let mut pending = self.pending.clone();
        let log = self.log;
        std::thread::Builder::new()
            .name("update-watchdog".into())
            .spawn(move || {
                // A word on the channel (or the trial gone) ends the watch.
                if !matches!(
                    rx.recv_timeout(limit),
                    Err(crossbeam_channel::RecvTimeoutError::Timeout)
                ) {
                    return;
                }
                pending.phase = Phase::Failed;
                pending.detail = format!("not healthy within {} s", limit.as_secs());
                log.error(format_args!(
                    "update: {}; restarting to roll back",
                    pending.detail
                ));
                if state::write(&paths.pending(), &pending).is_ok() {
                    restart();
                }
            })
            .map_err(|e| UpdateError::io(&self.layout.dir().join("update"), e))?;
        self.watchdog = Some(tx);
        Ok(())
    }

    fn stop_watchdog(&mut self) {
        if let Some(tx) = self.watchdog.take() {
            let _ = tx.try_send(());
        }
    }

    /// The new version is serving: the update is done. `previous/` stays for `update
    /// rollback`.
    ///
    /// # Errors
    /// [`UpdateError::Io`] when the state cannot be written.
    pub fn healthy(mut self) -> Result<(), UpdateError> {
        self.stop_watchdog();
        let paths = Paths::new(&self.layout);
        let p = &self.pending;
        state::update_state(&paths, |s| {
            s.last = Some(Outcome {
                kind: OutcomeKind::Updated,
                from: p.from.clone(),
                to: p.to.clone(),
                at_ms: self.clock.now_ms(),
                detail: String::new(),
            });
            s.latest = Some(p.to.clone());
        })?;
        state::remove(&paths.pending())?;
        self.log.info(format_args!(
            "update: {} → {} done; healthy (zaun-host update rollback undoes it)",
            p.from, p.to
        ));
        Ok(())
    }

    /// The new version could not start (`why`), and everything it opened is closed: roll back
    /// now. Returns the old binary's path, to start.
    ///
    /// # Errors
    /// [`UpdateError`] when the rollback fails.
    pub fn failed(mut self, why: &str) -> Result<PathBuf, UpdateError> {
        self.stop_watchdog();
        roll_back(
            &self.layout,
            &self.pending,
            why,
            self.clock.now_ms(),
            self.log,
        )
    }
}
