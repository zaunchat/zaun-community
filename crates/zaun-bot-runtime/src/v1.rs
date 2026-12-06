//! Bots built against `zaun:bot@0.1.0` (wit/0.1.0/). The component model has no optional
//! imports, so the runtime links every contract version side by side: wasmtime keys `0.1.x`,
//! `0.2.x` and `0.3.x` apart, so one [`Linker`] holds every set of names without clashing.
//!
//! Every 0.1.0 type but `member`, `channel`, `voice-state` and `voice-event` has exactly the
//! shape of its 0.3.0 namesake, and wasmtime checks component types by structure, not by Rust
//! type. So the 0.1.0 imports call the 0.3.0 implementation with the 0.3.0 Rust types, and
//! only the records that changed are converted ([`shapes`]): 0.1.0 bots never see a member's
//! voice channel, a channel's retention, the player's new fields or the new voice events.
//! 0.2.0 bots are the `v2` module's.

mod exports;
mod imports;
mod shapes;

pub(crate) use exports::Exports;
pub(crate) use imports::{add_to_linker, forward};

/// The contract versions this runtime runs, oldest first.
pub const SUPPORTED_WORLDS: [&str; 3] = [
    "zaun:bot/bot@0.1.0",
    "zaun:bot/bot@0.2.0",
    "zaun:bot/bot@0.3.0",
];

/// Which contract a component was built against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum World {
    V1,
    V2,
    V3,
}

impl World {
    /// The version of the `zaun:bot` interfaces `component` imports (an export's types come
    /// from an imported interface, so every bot imports at least `types`).
    pub(crate) fn of(
        engine: &wasmtime::Engine,
        component: &wasmtime::component::Component,
    ) -> Result<Self, String> {
        let mut found = None;
        for (name, _) in component.component_type().imports(engine) {
            let Some(rest) = name.strip_prefix("zaun:bot/") else {
                continue;
            };
            let version = rest.split_once('@').map_or("", |(_, v)| v);
            let world = match version {
                "0.1.0" => Self::V1,
                "0.2.0" => Self::V2,
                "0.3.0" => Self::V3,
                other => {
                    return Err(format!(
                        "built for zaun:bot@{other}; this host runs {}",
                        SUPPORTED_WORLDS.join(", ")
                    ));
                }
            };
            if found.is_some_and(|f| f != world) {
                return Err("imports two zaun:bot versions".to_owned());
            }
            found = Some(world);
        }
        found.ok_or_else(|| "imports no zaun:bot interface".to_owned())
    }
}
