//! The bot under development: a `.zbot` file (what `zbot pack --unsigned` writes) or a bare
//! component, repacked unsigned for every load with a dev version that rises with each
//! reload, so the engine takes it as an update of the same bot and its storage stays.

use std::cmp::Ordering;
use std::path::Path;

use serde_json::{Map, Value, json};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::signed::{
    BotPackage, SUPPORTED_WORLDS, compare_versions, parse_package, write_unsigned_package,
};

use crate::prelude::*;

/// A bot file's parts.
#[derive(Debug, Clone)]
pub struct DevBot {
    /// The manifest JSON object.
    pub manifest: Map<String, Value>,
    /// `zaun:bot/bot@<semver>`.
    pub world: String,
    /// The WebAssembly component.
    pub component: Vec<u8>,
}

impl DevBot {
    /// Reads `path`: a `.zbot` package (signed or not), or a bare `.wasm` component with a
    /// made-up manifest asking for every capability.
    ///
    /// # Errors
    /// [`HostError::Dev`] when the file cannot be read or is not a package or component.
    pub fn load(path: &Path) -> Result<Self, HostError> {
        let bytes =
            std::fs::read(path).map_err(|e| HostError::Dev(format!("{}: {e}", path.display())))?;
        let bad = |why: String| HostError::Dev(format!("{}: {why}", path.display()));
        if bytes.starts_with(b"ZBOT") {
            let p = parse_package(&bytes).map_err(|e| bad(e.to_string()))?;
            let manifest = match serde_json::from_slice(&p.manifest) {
                Ok(Value::Object(m)) => m,
                _ => return Err(bad("the manifest is not a JSON object".into())),
            };
            return Ok(Self {
                manifest,
                world: p.header.world,
                component: p.component,
            });
        }
        if !bytes.starts_with(b"\0asm") {
            return Err(bad(
                "neither a .zbot package nor a WebAssembly component".into()
            ));
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("bot");
        Ok(Self {
            manifest: wasm_manifest(stem),
            world: world_of(&bytes),
            component: bytes,
        })
    }

    /// The manifest's `app_id`.
    #[must_use]
    pub fn app_id(&self) -> &str {
        self.manifest
            .get("app_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    /// The manifest's `version`.
    #[must_use]
    pub fn version(&self) -> &str {
        self.manifest
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("0.0.0")
    }

    /// An unsigned package of this bot at `version`.
    ///
    /// # Errors
    /// [`HostError::Dev`] for a manifest or component the package format refuses.
    pub fn package(&self, version: &str, now_ms: u64) -> Result<Vec<u8>, HostError> {
        let mut manifest = self.manifest.clone();
        manifest.insert("version".into(), json!(version));
        let manifest = serde_json::to_vec(&manifest).map_err(|e| HostError::Dev(e.to_string()))?;
        let header = BotPackage {
            app_id: self.app_id().to_owned(),
            version: version.to_owned(),
            publisher_key: None,
            world: self.world.clone(),
            manifest_sha3: content_hash(&manifest),
            component_sha3: content_hash(&self.component),
            created_at: now_ms,
        };
        write_unsigned_package(&header, &manifest, &self.component)
            .map_err(|e| HostError::Dev(format!("cannot pack the bot: {e}")))
    }
}

/// The version the `n`th load gets: the manifest's `MAJOR.MINOR.PATCH` with `-dev.n`, above
/// `installed` (the running version), keeping the running core when the manifest's went down.
#[must_use]
pub fn dev_version(manifest: &str, installed: Option<&str>, n: u64) -> String {
    let core = |v: &str| v.split(['-', '+']).next().unwrap_or("0.0.0").to_owned();
    let mut version = format!("{}-dev.{n}", core(manifest));
    if compare_versions(&version, "0.0.0").is_none() {
        version = format!("0.0.0-dev.{n}");
    }
    if let Some(running) = installed
        && compare_versions(&version, running) != Some(Ordering::Greater)
    {
        version = format!("{}-dev.{n}", core(running));
    }
    version
}

/// The newest supported `zaun:bot` world a component imports (`zaun:bot/<iface>@<semver>`),
/// or the newest supported one when none is found.
#[must_use]
pub fn world_of(component: &[u8]) -> String {
    let needle = b"zaun:bot/";
    let mut best: Option<&str> = None;
    for at in 0..component.len().saturating_sub(needle.len()) {
        if !component[at..].starts_with(needle) {
            continue;
        }
        let rest = &component[at + needle.len()..];
        let len = rest
            .iter()
            .take(64)
            .take_while(|b| b.is_ascii_graphic())
            .count();
        let Ok(name) = std::str::from_utf8(&rest[..len]) else {
            continue;
        };
        let Some((_, version)) = name.split_once('@') else {
            continue;
        };
        let version = version.trim_end_matches(|c: char| !c.is_ascii_digit());
        let found = SUPPORTED_WORLDS
            .iter()
            .find(|w| w.strip_prefix("zaun:bot/bot@") == Some(version));
        if let Some(w) = found
            && best.is_none_or(|b| compare_versions(w, b) == Some(Ordering::Greater))
        {
            best = Some(w);
        }
    }
    best.or(SUPPORTED_WORLDS.last().copied())
        .unwrap_or_default()
        .to_owned()
}

/// The manifest of a bare component: `dev.local.<stem>`, every capability but `review` and
/// the network, every event and every permission (it runs in a throwaway community).
fn wasm_manifest(stem: &str) -> Map<String, Value> {
    let label: String = stem
        .chars()
        .take(48)
        .map(|c| c.to_ascii_lowercase())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let label = label.trim_matches('-');
    let label = if label.is_empty() { "bot" } else { label };
    let name: String = stem.chars().take(32).collect();
    let permissions = serde_json::to_value(zaun_community_protocol::bits::Permissions::KNOWN)
        .unwrap_or_else(|_| json!("0"));
    let manifest = json!({
        "app_id": format!("dev.local.{label}"),
        "version": "0.0.0",
        "name": if name.is_empty() { "bot".to_owned() } else { name },
        "permissions": permissions,
        "events": ["*"],
        "capabilities": {
            "message_content": true, "members": true, "presence": true, "timers": true,
            "attachments": true, "dms": true, "voice": true, "storage_bytes": 16 << 20,
        },
    });
    match manifest {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}
