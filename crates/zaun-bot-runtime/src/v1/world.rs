//! Which `zaun:bot` contract a component was built against.

/// The contract versions this runtime runs, oldest first.
pub const SUPPORTED_WORLDS: [&str; 7] = [
    "zaun:bot/bot@0.1.0",
    "zaun:bot/bot@0.2.0",
    "zaun:bot/bot@0.3.0",
    "zaun:bot/bot@0.4.0",
    "zaun:bot/bot@0.5.0",
    "zaun:bot/bot@0.6.0",
    "zaun:bot/bot@1.1.0",
];

/// Which contract a component was built against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum World {
    V1,
    V2,
    V3,
    V4,
    V5,
    V6,
    /// Any 1.x: one additive world (ADR-0021), linked to the 1.1.0 definitions; a bot that
    /// imports a function this host lacks fails at link, naming it.
    One,
}

impl World {
    /// Built against a contract whose event cases need no conversion: 0.5.0, or 0.6.0 and
    /// 1.x, which added no event case.
    pub(crate) const fn is_newest(self) -> bool {
        matches!(self, Self::V5 | Self::V6 | Self::One)
    }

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
                "0.4.0" => Self::V4,
                "0.5.0" => Self::V5,
                "0.6.0" => Self::V6,
                v if v.starts_with("1.") => Self::One,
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
