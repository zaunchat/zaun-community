//! `zaun-host bot registry list | reset NAME|KEY_ID`: read from the configuration and the data
//! directory, with no running host. `list` fetches each catalog (or reads its mirror) to
//! say whether it is current, and records its serial like any verification.

use std::sync::Arc;

use zaun_community_engine::clock::SystemClock;
use zaun_registry::signing::{FileSeenStore, SeenStore};
use zaun_registry::spec::KeyId;

use super::args::RegistryOp;
use crate::config::FileConfig;
use crate::error::HostError;
use crate::log::{Level, Logger};
use crate::registry::{self, say};

/// Runs `bot registry …`.
pub(super) fn registry(config: &FileConfig, op: &RegistryOp, yes: bool) -> Result<(), HostError> {
    let registries = registry::load(&config.bots, Logger::new(Level::Off))?;
    let seen_path = config.layout().registry_seen();
    let mut seen = FileSeenStore::new(&seen_path);
    match op {
        RegistryOp::List => {
            for note in registries.notes() {
                say!("{note}");
            }
            let client = registry::network_client(
                registries.clone(),
                config.bots.http_proxy.as_deref(),
                &seen_path,
                Arc::new(SystemClock),
            );
            for r in registries.list() {
                let stored = seen
                    .get(&r.id)
                    .map_err(|d| HostError::Control(say(&d)))?
                    .map_or_else(|| "none".to_owned(), |s| s.serial.to_string());
                let state = match client.catalog(r) {
                    Ok(c) => match c.installable() {
                        Ok(()) => format!("current until {}", c.catalog.expires),
                        Err(d) => say(&d),
                    },
                    Err(e) => e,
                };
                let from = r.mirror_dir.as_ref().map_or_else(
                    || r.url.to_string(),
                    |d| format!("{} (mirror {})", r.url, d.display()),
                );
                say!("{}", r.name);
                let mark = serde_json::to_value(registries.kind(&r.id)).unwrap_or_default();
                say!("  key {}  mark {}", r.id, mark.as_str().unwrap_or("?"));
                say!("  {from}");
                say!("  stored serial {stored}; {state}");
            }
            Ok(())
        }
        RegistryOp::Reset(name) => {
            let (label, id) = reset_target(&registries, name).map_err(HostError::Control)?;
            if !yes
                && !super::bot::confirm(&format!(
                    "Forget the stored catalog serial of {label}? An older catalog of it will then be accepted once. [y/N] "
                ))
            {
                return Err(HostError::Invalid("not reset"));
            }
            seen.reset(&id).map_err(|d| HostError::Control(say(&d)))?;
            say!("forgot the stored serial of {label}");
            Ok(())
        }
    }
}

/// What `reset` forgets: a configured registry by name, or by key id one that is no longer
/// configured (its serial stays stored after it is removed from the configuration).
fn reset_target(registries: &registry::Registries, name: &str) -> Result<(String, KeyId), String> {
    match registries.by_name(name) {
        Ok(r) => Ok((format!("\"{name}\" (key {})", r.id), r.id)),
        Err(e) => name
            .parse::<KeyId>()
            .map(|id| (format!("key {id}"), id))
            .map_err(|_| e),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::reset_target;
    use crate::registry::test_kit::{Reg, config};
    use crate::registry::{BuiltinKeys, Registries};

    #[test]
    fn reset_takes_a_name_or_the_key_id_of_a_removed_registry() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp/registry-tests/reset-target");
        let acme = Reg::new(&root, "acme");
        let gone = Reg::new(&root, "gone");
        let registries = Registries::new(&config(&[&acme]), BuiltinKeys::default());
        assert_eq!(reset_target(&registries, "acme").unwrap().1, acme.key.id());
        let id = gone.key.id();
        assert_eq!(reset_target(&registries, &id.to_string()).unwrap().1, id);
        assert!(reset_target(&registries, "nope").is_err());
    }
}
