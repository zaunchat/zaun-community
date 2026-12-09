//! `zaun-host update check | apply | rollback` (ADR-0021 §7), and the hidden `update
//! preflight` the old binary runs on the new one.

use std::io::BufRead;
use std::path::Path;
use std::sync::Arc;

use zaun_community_engine::clock::{Clock, SystemClock};

use super::args::{ConfigSource, UpdateOp};
use super::dispatch::config_path;
use crate::prelude::*;
use crate::update::install::{self, Target};
use crate::update::manifest::Verdict;
use crate::update::state::{self, OutcomeKind, Paths};
use crate::update::{self, Channel, Updater, Version};

/// Runs one `update` subcommand.
pub(super) fn update(
    source: &ConfigSource,
    op: &UpdateOp,
    channel: Option<Channel>,
    yes: bool,
) -> Result<(), HostError> {
    let path = config_path(source);
    let config = FileConfig::load(&path)?;
    match op {
        UpdateOp::Check => check(&config, channel),
        UpdateOp::Apply => apply(&config, &path, channel, yes),
        UpdateOp::Rollback => rollback(&config, yes),
        UpdateOp::Preflight(db) => preflight(&path, db),
    }
}

fn updater(config: &FileConfig) -> Result<Updater, HostError> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    Ok(Updater::new(config.update.clone(), config.layout(), clock)?)
}

fn target() -> Target {
    let exe = std::env::current_exe().ok();
    install::target(exe.as_deref(), install::in_container())
}

fn confirm(question: &str) -> bool {
    say!("{question} [y/N]");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    matches!(line.trim(), "y" | "Y" | "yes")
}

/// `update check`: prints what is available and what this install can do about it.
fn check(config: &FileConfig, channel: Option<Channel>) -> Result<(), HostError> {
    let u = updater(config)?;
    let channel = channel.unwrap_or(config.update.channel);
    say!(
        "zaun-host {} ({} channel; [update] mode = {:?})",
        u.current,
        channel.name(),
        config.update.mode.name()
    );
    let checked = u.check(channel)?;
    let Some(release) = &checked.release else {
        say!(
            "no release with a signed manifest on the {} channel yet",
            channel.name()
        );
        return Ok(());
    };
    let m = &release.manifest;
    say!(
        "latest: {} ({}, {}), signed by release key {}{}",
        m.version,
        m.channel.name(),
        if m.date.is_empty() {
            "no date"
        } else {
            &m.date
        },
        release.key_id,
        m.notes_url
            .as_deref()
            .map_or(String::new(), |u| format!("\n  notes: {u}"))
    );
    match &checked.verdict {
        Verdict::UpToDate => say!("up to date"),
        Verdict::Manual(why) => say!("not automatic: {why}"),
        Verdict::Newer => {
            let target = target();
            match &target {
                Target::Replaceable(exe) => say!(
                    "newer: `zaun-host update apply` verifies, tries and installs it over {}",
                    exe.display()
                ),
                Target::Container => say!("newer; in a container, update the image:"),
                Target::Fixed(why) => {
                    say!("newer; this install can't replace itself ({why}); by hand:")
                }
            }
            if !matches!(target, Target::Replaceable(_)) {
                say!("{}", install::manual_steps(release, &target, update::ARCH));
            }
            if u.skipped(m.version) {
                say!(
                    "note: {} was rolled back here before; automatic updates skip it",
                    m.version
                );
            }
        }
    }
    Ok(())
}

/// `update apply`.
fn apply(
    config: &FileConfig,
    config_path: &Path,
    channel: Option<Channel>,
    yes: bool,
) -> Result<(), HostError> {
    let u = updater(config)?;
    let channel = channel.unwrap_or(config.update.channel);
    let checked = u.check(channel)?;
    let release = match (&checked.verdict, &checked.release) {
        (Verdict::Newer, Some(r)) => r,
        (Verdict::Manual(why), _) => {
            say!("{why}");
            return Err(HostError::Invalid("this update needs the operator"));
        }
        _ => {
            say!(
                "zaun-host {} is up to date ({} channel)",
                u.current,
                channel.name()
            );
            return Ok(());
        }
    };
    let version = release.manifest.version;
    let exe = match target() {
        Target::Replaceable(exe) => exe,
        t => {
            say!(
                "zaun-host {version} is available, but this install can't replace itself; by hand:"
            );
            say!("{}", install::manual_steps(release, &t, update::ARCH));
            return Err(match t {
                Target::Container => HostError::Invalid("in a container: update the image"),
                _ => HostError::Invalid("the binary can't be replaced by this user"),
            });
        }
    };
    let layout = config.layout();
    let running = StoreLock::is_held(&layout.simplex_dir());
    say!(
        "zaun-host {} → {version} ({} channel), signed by release key {}",
        u.current,
        channel.name(),
        release.key_id
    );
    say!(
        "  replaces {}; databases and binary are kept in {} for `update rollback`",
        exe.display(),
        Paths::new(&layout).previous().display()
    );
    if running {
        say!("  the running host stops for a moment and restarts as {version}");
    }
    if !yes && !confirm("Install it?") {
        say!("nothing changed");
        return Ok(());
    }
    say!("downloading and verifying, then trying it on a copy of host.db…");
    let staged = u.stage(release, config_path, running)?;
    if running {
        let paths = Paths::new(&layout);
        state::write_bytes(&paths.apply_request(), b"", 0o600)?;
        say!("staged {version}; the running host applies it within ~10 seconds (see its log)");
        return Ok(());
    }
    update::swap::swap(&layout, &staged, &exe, Version::current())?;
    say!("installed {version} over {}", exe.display());
    say!("  start the host (systemctl start zaun-host): its first start is a trial, and it");
    say!(
        "  rolls back to {} by itself if it does not come up",
        u.current
    );
    Ok(())
}

/// `update rollback`.
fn rollback(config: &FileConfig, yes: bool) -> Result<(), HostError> {
    let layout = config.layout();
    let paths = Paths::new(&layout);
    let Some(prev) = update::swap::previous(&paths) else {
        return Err(update::UpdateError::NothingToRollBack.into());
    };
    if StoreLock::is_held(&layout.simplex_dir()) {
        return Err(HostError::Invalid(
            "stop the host first (systemctl stop zaun-host)",
        ));
    }
    say!(
        "roll back {} → {}: puts back {} and the databases from before the update",
        prev.replaced_by,
        prev.version,
        prev.exe.display()
    );
    say!("  everything since the update (messages, members, settings) is lost, and clients resync");
    if !yes && !confirm("Roll back?") {
        say!("nothing changed");
        return Ok(());
    }
    let now = SystemClock.now_ms();
    update::swap::roll_back(
        &layout,
        OutcomeKind::RolledBackByHand,
        "zaun-host update rollback",
        true,
        now,
    )?;
    say!("rolled back to {}; start the host again", prev.version);
    say!("  automatic updates skip {} from now on", prev.replaced_by);
    Ok(())
}

/// `update preflight --config F --db COPY`: this binary loads the config and migrates the copy.
/// Kept stable across releases: an older binary runs it on a newer one.
fn preflight(config_path: &Path, db: &Path) -> Result<(), HostError> {
    let _config = FileConfig::load(config_path)?;
    if db.exists() {
        let writer = zaun_community_engine::db::Writer::open(db)?;
        drop(writer);
    }
    say!(
        "preflight ok: config loads, host.db migrates to schema {}",
        zaun_community_engine::db::SCHEMA_VERSION
    );
    Ok(())
}
