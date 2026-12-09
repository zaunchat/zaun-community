//! The update thread of `zaun-host run` (ADR-0021 §3, §7): checks every `check_hours`, logs
//! a newer release (`notify`), stages and applies one in the window (`auto`), and applies what
//! `zaun-host update apply` staged. Applying means: hand the staged release to `run` and close
//! the host; `run` then backs up, swaps and `exec`s ([`super::swap`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};

use super::install::{self, Target};
use super::manifest::Verdict;
use super::stage::{self, Staged};
use super::state::{self, Paths};
use super::{ARCH, Mode, Updater};
use crate::host::HostCloser;
use crate::log::Logger;

/// How often the thread looks for an `update apply` request.
const POLL: Duration = Duration::from_secs(10);
/// The first check, after the start (plus a random part of [`SPREAD_MS`]).
const FIRST_CHECK_MS: u64 = 60_000;
/// Spread of every check, so hosts don't call at the same minute.
const SPREAD_MS: u64 = 10 * 60_000;
/// After a failed check, the next one.
const RETRY_MS: u64 = 60 * 60_000;

/// The release `run` applies once the host has stopped.
pub type Handoff = Arc<Mutex<Option<Staged>>>;

/// The running update thread; dropping it stops it.
#[derive(Debug)]
pub struct Runner {
    stop: Option<Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Runner {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn random_below(n: u64) -> u64 {
    let mut b = [0u8; 8];
    if getrandom::fill(&mut b).is_err() || n == 0 {
        return 0;
    }
    u64::from_le_bytes(b) % n
}

struct Loop {
    updater: Updater,
    target: Target,
    config_path: PathBuf,
    closer: HostCloser,
    handoff: Handoff,
    log: Logger,
    told: Option<String>,
}

impl Runner {
    /// Starts the thread for the host `closer` closes.
    ///
    /// # Errors
    /// [`super::UpdateError::Io`] when the thread cannot start.
    pub fn start(
        updater: Updater,
        target: Target,
        config_path: PathBuf,
        closer: HostCloser,
        handoff: Handoff,
        log: Logger,
    ) -> Result<Self, super::UpdateError> {
        let (tx, rx) = bounded::<()>(0);
        let mut l = Loop {
            updater,
            target,
            config_path,
            closer,
            handoff,
            log,
            told: None,
        };
        let dir = l.updater.layout.dir().to_owned();
        let thread = std::thread::Builder::new()
            .name("update".into())
            .spawn(move || l.run(&rx))
            .map_err(|e| super::UpdateError::io(&dir, e))?;
        Ok(Self {
            stop: Some(tx),
            thread: Some(thread),
        })
    }
}

impl Loop {
    fn now(&self) -> u64 {
        self.updater.clock.now_ms()
    }

    fn run(&mut self, stop: &Receiver<()>) {
        let mode = self.updater.config.mode;
        let mut next = self.now() + FIRST_CHECK_MS + random_below(SPREAD_MS);
        // A staged release waiting for the window.
        let mut waiting: Option<Staged> = None;
        loop {
            match stop.recv_timeout(POLL) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return,
            }
            if self.requested() {
                return;
            }
            if let Some(staged) = waiting.take() {
                if self.in_window() {
                    self.apply(staged);
                    return;
                }
                waiting = Some(staged);
            }
            if mode == Mode::Off || self.now() < next {
                continue;
            }
            next = match self.check(mode) {
                Ok(staged) => {
                    waiting = staged;
                    let every = u64::from(self.updater.config.check_hours) * 3_600_000;
                    self.now() + every - SPREAD_MS / 2 + random_below(SPREAD_MS)
                }
                Err(e) => {
                    self.log.warn(format_args!("update: check failed: {e}"));
                    self.now() + RETRY_MS
                }
            };
        }
    }

    /// Hands the staged release to `run` and closes the host.
    fn apply(&self, staged: Staged) {
        self.log.info(format_args!(
            "update: applying {}: stopping the host",
            staged.version()
        ));
        if let Ok(mut slot) = self.handoff.lock() {
            *slot = Some(staged);
        }
        self.closer.close();
    }

    /// `zaun-host update apply` staged a release and asked for it: apply it now.
    fn requested(&self) -> bool {
        let paths = Paths::new(&self.updater.layout);
        if !paths.apply_request().exists() {
            return false;
        }
        let _ = state::remove(&paths.apply_request());
        if !matches!(self.target, Target::Replaceable(_)) {
            self.log.warn(format_args!(
                "update: an update was asked for, but this install cannot replace its binary"
            ));
            return false;
        }
        match stage::load(&self.updater.layout, self.updater.keys, ARCH) {
            Ok(Some(staged)) if staged.version() > self.updater.current => {
                self.apply(staged);
                true
            }
            Ok(_) => {
                self.log.warn(format_args!(
                    "update: an update was asked for, but nothing newer is staged"
                ));
                false
            }
            Err(e) => {
                self.log
                    .error(format_args!("update: the staged release: {e}"));
                false
            }
        }
    }

    fn in_window(&self) -> bool {
        self.updater
            .config
            .window
            .is_none_or(|w| w.contains(self.now()))
    }

    /// One check; a release staged for `auto`, to apply in the window.
    fn check(&mut self, mode: Mode) -> Result<Option<Staged>, super::UpdateError> {
        let channel = self.updater.config.channel;
        let checked = self.updater.check(channel)?;
        let Some(release) = checked.release.as_ref() else {
            return Ok(None);
        };
        let version = release.manifest.version;
        let first_time = self.told.as_deref() != Some(&version.to_string());
        match &checked.verdict {
            Verdict::UpToDate => return Ok(None),
            Verdict::Manual(why) => {
                if first_time {
                    self.log.warn(format_args!("update: {why}"));
                    self.told = Some(version.to_string());
                }
                return Ok(None);
            }
            Verdict::Newer => {}
        }
        let auto = mode == Mode::Auto;
        let replaceable = matches!(self.target, Target::Replaceable(_));
        if first_time {
            self.told = Some(version.to_string());
            let how = match (&self.target, auto) {
                (Target::Replaceable(_), true) => match self.updater.config.window {
                    Some(w) => format!(
                        "installing it between {:02}:{:02} and {:02}:{:02} UTC",
                        w.start / 60,
                        w.start % 60,
                        w.end / 60,
                        w.end % 60
                    ),
                    None => "installing it now".into(),
                },
                (Target::Replaceable(_), false) => "zaun-host update apply installs it".into(),
                (Target::Container, _) => format!(
                    "pull {}:{version} and recreate the container",
                    install::IMAGE
                ),
                (Target::Fixed(why), _) => {
                    format!("{why}: `zaun-host update check` prints the commands")
                }
            };
            self.log.info(format_args!(
                "update: zaun-host {version} is available ({} channel, signed by release key {}); this host runs {}: {how}",
                channel.name(),
                release.key_id,
                self.updater.current
            ));
        }
        if !auto || !replaceable {
            return Ok(None);
        }
        if self.updater.skipped(version) {
            if first_time {
                self.log.warn(format_args!(
                    "update: {version} was rolled back here before; not installing it by itself"
                ));
            }
            return Ok(None);
        }
        let staged = match stage::load(&self.updater.layout, self.updater.keys, ARCH) {
            Ok(Some(s)) if s.version() == version => s,
            _ => {
                let s = self.updater.stage(release, &self.config_path, true)?;
                self.log.info(format_args!(
                    "update: {version} downloaded, verified and tried on a copy of host.db"
                ));
                s
            }
        };
        Ok(Some(staged))
    }
}
