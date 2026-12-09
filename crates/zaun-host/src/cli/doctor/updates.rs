//! The `update` line (ADR-0021 §7): the policy, and what `update/` says about the last check
//! and update. Reads local files only; doctor never asks for a release.

use super::Report;
use crate::config::FileConfig;
use crate::update::state::{self, OutcomeKind, Paths, Pending, Phase};
use crate::update::{Mode, Version, install, utc};

/// The label.
pub(super) const LABEL: &str = "update";

pub(super) fn check(config: &FileConfig, report: &mut Report) {
    let u = &config.update;
    let paths = Paths::new(&config.layout());
    let mut policy = format!("{}, {} channel", u.mode.name(), u.channel.name());
    if u.mode == Mode::Auto {
        let exe = std::env::current_exe().ok();
        match install::target(exe.as_deref(), install::in_container()) {
            install::Target::Replaceable(_) => {}
            install::Target::Container => policy.push_str(" (in a container: notify only)"),
            install::Target::Fixed(why) => {
                report.warn(LABEL, format!("{policy}, but only notifies: {why}"));
                policy.clear();
            }
        }
    }
    match state::read::<Pending>(&paths.pending()) {
        Ok(Some(p)) => {
            let what = match p.phase {
                Phase::Swapped => "installed, not started yet",
                Phase::Trial | Phase::Failed => {
                    "did not finish its first start; the next run rolls it back"
                }
            };
            report.warn(LABEL, format!("the update {} → {} {what}", p.from, p.to));
            return;
        }
        Ok(None) => {}
        Err(e) => {
            report.warn(LABEL, format!("update/pending.json: {e}"));
            return;
        }
    }
    let s = state::load_state(&paths);
    let current = Version::current();
    let last = s.last.as_ref().map(|o| {
        let at = utc(o.at_ms);
        match o.kind {
            OutcomeKind::Updated => format!("; updated {} → {} at {at}", o.from, o.to),
            OutcomeKind::RolledBack => {
                format!(
                    "; {} was rolled back to {} at {at} ({})",
                    o.to, o.from, o.detail
                )
            }
            OutcomeKind::RolledBackByHand => {
                format!("; rolled back by hand from {} to {} at {at}", o.to, o.from)
            }
        }
    });
    let last = last.unwrap_or_default();
    if u.mode == Mode::Off {
        if !policy.is_empty() {
            report.ok(LABEL, format!("{policy}: no checks{last}"));
        }
        return;
    }
    let newer = s
        .latest
        .as_deref()
        .and_then(Version::parse)
        .filter(|v| *v > current);
    let checked = s.checked_ms.map_or("never checked yet".to_owned(), |ms| {
        format!("last checked {}", utc(ms))
    });
    if let Some(v) = newer {
        report.warn(
            LABEL,
            format!("{v} is available (this is {current}; zaun-host update check){last}"),
        );
    } else if let Some(e) = &s.check_error {
        report.warn(LABEL, format!("{policy}; the last check failed: {e}{last}"));
    } else if s
        .last
        .as_ref()
        .is_some_and(|o| o.kind == OutcomeKind::RolledBack)
    {
        report.warn(LABEL, format!("{policy}, {checked}{last}"));
    } else if !policy.is_empty() {
        report.ok(LABEL, format!("{policy}, {checked}{last}"));
    }
}
