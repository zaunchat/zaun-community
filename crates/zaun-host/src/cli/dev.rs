//! `zaun-host dev`: the dev session on standard input and output.

use std::io::BufRead;

use crossbeam_channel::unbounded;

use crate::dev::{self, DevOptions};
use crate::prelude::*;

/// Runs [`dev::run`] on stdin and stdout; the notice goes to standard error.
pub(super) fn dev(opts: &DevOptions) -> Result<(), HostError> {
    eprintln!(
        "zaun-host dev: DEVELOPMENT ONLY — a throwaway local community, no networking, every \
         capability the bot asks for granted"
    );
    let (tx, input) = unbounded();
    std::thread::Builder::new()
        .name("zaun-dev-stdin".to_owned())
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        })
        .map_err(HostError::Thread)?;
    let mut out = std::io::stdout().lock();
    dev::run(opts, &input, &mut out)
}
