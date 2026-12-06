//! Bots need executable memory: wasmtime compiles each bot and maps the code executable. A
//! host under a write-xor-execute policy (`MemoryDenyWriteExecute=yes` in
//! `deploy/zaun-host.service`) would fail every bot as it loads, so it turns bots off at start
//! instead, with one clear error, and serves everything else. `deploy/zaun-host-bots.conf`
//! lifts the policy for hosts that run bots.

use crate::config::BotsConfig;
use crate::log::Logger;

/// What the operator reads when bots are on but compiled code may not run.
const HELP: &str = "hosted bots need executable memory for their compiled code. Under \
     systemd, MemoryDenyWriteExecute=yes forbids it: install deploy/zaun-host-bots.conf as a \
     drop-in (deploy/README.md) to run bots, or set [bots] enabled = false to keep the stricter \
     sandbox without this error";

/// Turns `bots` off, logging why, when `probe` says compiled code cannot run in this process.
/// Bots already off are left alone and the probe is not run.
pub(crate) fn bots_or_off(
    bots: &mut BotsConfig,
    log: Logger,
    probe: impl FnOnce() -> Result<(), String>,
) {
    if !bots.enabled {
        return;
    }
    if let Err(e) = probe() {
        log.error(format_args!("bots off: {HELP} (probe: {e})"));
        bots.enabled = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::Level;

    fn on() -> BotsConfig {
        BotsConfig {
            enabled: true,
            ..BotsConfig::default()
        }
    }

    #[test]
    fn denied_executable_memory_turns_bots_off_instead_of_failing_later() {
        let mut bots = on();
        bots_or_off(&mut bots, Logger::new(Level::Error), || {
            Err("Permission denied".into())
        });
        assert!(!bots.enabled);
    }

    #[test]
    fn bots_stay_on_where_compiled_code_runs_and_off_bots_are_not_probed() {
        let mut bots = on();
        bots_or_off(&mut bots, Logger::new(Level::Error), || Ok(()));
        assert!(bots.enabled);
        let mut off = BotsConfig {
            enabled: false,
            ..BotsConfig::default()
        };
        bots_or_off(&mut off, Logger::new(Level::Error), || {
            panic!("probed bots that are off")
        });
        assert!(!off.enabled);
    }

    #[test]
    fn this_test_process_may_run_compiled_code() {
        assert_eq!(zaun_bot_runtime::wx::executable_memory(), Ok(()));
    }
}
