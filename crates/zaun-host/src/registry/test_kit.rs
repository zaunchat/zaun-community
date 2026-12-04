//! Signed registries built in tests: keys generated here, packages signed here, catalogs and
//! history files written to a `mirror_dir` (or served by a `MockFetch`).
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use zaun_community_engine::clock::Clock;
use zaun_community_protocol::crypto::{SecretKey, content_hash, publisher_id};
use zaun_community_protocol::signed::{BotPackage, SignedObject, parse_package, write_package};
use zaun_registry::keys::{KeyKind, SecretKeyFile};
use zaun_registry::signing::sign_catalog;
use zaun_registry::spec::{KeyId, RegistryKey, Sha3Hex};

use super::{Registries, RegistryClient};
use crate::config::{BotsConfig, RegistryConfig};

pub const DAY: u64 = 86_400;
/// The tests' clock, Unix seconds.
pub const NOW: u64 = 1_800_000_000;
pub const SEND: u64 = 1 << 16 | 1;

/// A clock at a fixed time.
#[derive(Debug)]
pub struct Fixed(pub u64);

impl Clock for Fixed {
    fn now_ms(&self) -> u64 {
        self.0 * 1000
    }
}

/// The hex `SHA3-256` of `bytes`.
pub fn sha3_hex(bytes: &[u8]) -> String {
    Sha3Hex::from_bytes(&content_hash(bytes)).to_string()
}

/// A `.zbot` signed by `key`, built for `world`.
pub fn package_for(app: &str, version: &str, key: &SecretKey, caps: Value, world: &str) -> Vec<u8> {
    let manifest = serde_json::to_vec(&json!({"app_id": app, "version": version,
        "name": "Ping", "permissions": SEND.to_string(), "capabilities": caps}))
    .unwrap();
    let component = format!("component of {app} {version}").into_bytes();
    let header = BotPackage {
        app_id: app.into(),
        version: version.into(),
        publisher_key: Some(key.public_key()),
        world: world.into(),
        manifest_sha3: content_hash(&manifest),
        component_sha3: content_hash(&component),
        created_at: 1,
    };
    write_package(&header.sign(key).unwrap(), &manifest, &component).unwrap()
}

/// A `.zbot` signed by `key` for `zaun:bot/bot@0.1.0`.
pub fn package(app: &str, version: &str, key: &SecretKey, caps: Value) -> Vec<u8> {
    package_for(app, version, key, caps, "zaun:bot/bot@0.1.0")
}

/// A catalog release of `bytes`, served from the registry's GitHub releases.
pub fn release(app: &str, bytes: &[u8]) -> Value {
    let parsed = parse_package(bytes).unwrap();
    let v = zaun_community_protocol::signed::verify_package(parsed, false).unwrap();
    let version = v.header.version.clone();
    let channel = if version.contains('-') {
        "prerelease"
    } else {
        "stable"
    };
    let manifest: Value = serde_json::from_slice(&v.manifest).unwrap();
    json!({
        "version": version, "channel": channel, "date": "2027-01-15",
        "url": format!("https://github.com/acme/bots/releases/download/{app}%40{version}/{app}-{version}.zbot"),
        "sha3": Sha3Hex::from_bytes(&content_hash(bytes)).to_string(),
        "size": bytes.len(),
        "header_hash": Sha3Hex::from_bytes(&v.header_hash).to_string(),
        "manifest_sha3": Sha3Hex::from_bytes(&v.header.manifest_sha3).to_string(),
        "key": KeyId(v.publisher.unwrap()).to_string(),
        "world": v.header.world,
        "created_at": 1,
        "manifest": manifest,
        "source": {"repo": "https://github.com/acme/ping", "rev": "3f1c9a7e52b04d8c6a1e9f0b2d7c4e8a5b6f9d01"},
    })
}

/// One bot of a test registry: its releases, highest version first, and which are latest.
#[derive(Debug, Clone)]
pub struct Bot {
    pub app_id: String,
    /// `(release JSON, package bytes)`, highest version first.
    pub releases: Vec<(Value, Vec<u8>)>,
}

/// A registry with its own key, publishing to a mirror directory.
pub struct Reg {
    pub name: String,
    pub secret: SecretKeyFile,
    pub key: RegistryKey,
    pub dir: PathBuf,
    pub publisher: SecretKey,
}

impl Reg {
    /// A registry named `name` publishing under `root/name`.
    pub fn new(root: &Path, name: &str) -> Self {
        let (secret, public) = SecretKeyFile::generate(KeyKind::Registry).unwrap();
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("history")).unwrap();
        std::fs::create_dir_all(dir.join("packages")).unwrap();
        Self {
            name: name.to_owned(),
            secret,
            key: RegistryKey(public.key),
            dir,
            publisher: SecretKey::generate().unwrap(),
        }
    }

    /// The `[[bots.registry]]` entry, read from the mirror directory.
    pub fn config(&self) -> RegistryConfig {
        RegistryConfig {
            name: self.name.clone(),
            url: format!("https://{}.example/catalog.json", self.name)
                .try_into()
                .unwrap(),
            key: self.key.clone(),
            mirror_dir: Some(self.dir.clone()),
            private: false,
        }
    }

    pub fn publisher_id(&self) -> KeyId {
        KeyId(publisher_id(&self.publisher.public_key()))
    }

    /// Catalog JSON for `bots`, valid from `issued` for 30 days, with serial `serial`.
    pub fn catalog_json(&self, bots: &[Bot], serial: u64, issued: u64, extra: &Value) -> Value {
        let entries: Vec<Value> = bots
            .iter()
            .map(|b| {
                let history = self.history_bytes(b);
                let unyanked = || {
                    b.releases
                        .iter()
                        .map(|(r, _)| r)
                        .filter(|r| r.get("yanked").is_none())
                };
                let stable = unyanked().find(|r| r["channel"] == "stable").cloned();
                let pre = unyanked()
                    .take_while(|r| r["channel"] == "prerelease")
                    .next()
                    .cloned();
                let mut latest = json!({});
                if let Some(s) = stable {
                    latest["stable"] = s;
                }
                if let Some(p) = pre {
                    latest["prerelease"] = p;
                }
                json!({
                    "app_id": b.app_id,
                    "listing": {"publisher": "acme", "summary": "Answers ping with pong.",
                        "categories": ["utility"], "license": "MIT",
                        "source": {"repo": "https://github.com/acme/ping"}},
                    "files": [],
                    "latest": latest,
                    "history": {"sha3": Sha3Hex::from_bytes(&content_hash(&history)).to_string(),
                        "releases": b.releases.len()},
                })
            })
            .collect();
        let mut c = json!({
            "spec": 1,
            "registry": {"id": self.key.id().to_string(), "name": "Acme bots", "profile": "official",
                "catalog_url": format!("https://{}.example/catalog.json", self.name),
                "artifact_hosts": ["github.com"],
                "redirect_hosts": ["objects.githubusercontent.com", "release-assets.githubusercontent.com"]},
            "serial": serial, "issued_at": issued, "expires": issued + 30 * DAY,
            "bots": entries,
            "publishers": [{"handle": "acme", "publisher": {"name": "Acme",
                "maintainers": [{"login": "acme-dev", "github_id": 1}],
                "keys": [{"id": self.publisher_id().to_string(), "added": "2027-01-01", "status": "active"}]},
                "verified_namespaces": []}],
            "advisories": [], "collections": [], "revoked_keys": [],
        });
        if let (Some(c), Some(e)) = (c.as_object_mut(), extra.as_object()) {
            c.extend(e.clone());
        }
        c
    }

    pub fn history_bytes(&self, b: &Bot) -> Vec<u8> {
        let releases: Vec<&Value> = b.releases.iter().map(|(r, _)| r).collect();
        serde_json::to_vec(&json!({"spec": 1, "app_id": b.app_id, "releases": releases})).unwrap()
    }

    /// Signs `catalog` with this registry's key.
    pub fn sign(&self, catalog: &Value) -> (Vec<u8>, String) {
        let bytes = serde_json::to_vec(catalog).unwrap();
        let sig = sign_catalog(&self.secret, &bytes).unwrap();
        (bytes, sig)
    }

    /// Publishes `bots` to the mirror: catalog, signature, histories and packages.
    pub fn publish(
        &self,
        bots: &[Bot],
        serial: u64,
        issued: u64,
        extra: &Value,
    ) -> (Vec<u8>, String) {
        let (bytes, sig) = self.sign(&self.catalog_json(bots, serial, issued, extra));
        self.write(&bytes, &sig);
        for b in bots {
            std::fs::write(
                self.dir.join(format!("history/{}.json", b.app_id)),
                self.history_bytes(b),
            )
            .unwrap();
            for (r, pkg) in &b.releases {
                let v = r["version"].as_str().unwrap();
                std::fs::write(
                    self.dir.join(format!("packages/{}-{v}.zbot", b.app_id)),
                    pkg,
                )
                .unwrap();
            }
        }
        (bytes, sig)
    }

    /// Writes a catalog and signature as they are.
    pub fn write(&self, bytes: &[u8], sig: &str) {
        std::fs::write(self.dir.join("catalog.json"), bytes).unwrap();
        std::fs::write(self.dir.join("catalog.json.sig"), sig).unwrap();
    }

    /// A bot with releases of `versions` (highest first) asking for `caps`.
    pub fn bot(&self, app: &str, versions: &[(&str, Value)]) -> Bot {
        Bot {
            app_id: app.to_owned(),
            releases: versions
                .iter()
                .map(|(v, caps)| {
                    let pkg = package(app, v, &self.publisher, caps.clone());
                    (release(app, &pkg), pkg)
                })
                .collect(),
        }
    }
}

/// `[bots]` with these registries and the built-in ones off.
pub fn config(regs: &[&Reg]) -> BotsConfig {
    BotsConfig {
        default_registries: false,
        registries: regs.iter().map(|r| r.config()).collect(),
        ..BotsConfig::default()
    }
}

/// A client over the mirrors of `regs` (no network), at time `now`, with the seen store in
/// `seen`.
pub fn client(regs: &[&Reg], builtin: super::BuiltinKeys, seen: &Path, now: u64) -> RegistryClient {
    let registries = Registries::new(&config(regs), builtin);
    RegistryClient::new(
        registries,
        Arc::new(zaun_registry::fetch::MockFetch::new()),
        seen,
        Arc::new(Fixed(now)),
    )
}

/// A hosted bot as the engine reports it: `version` of `app`, signed by `publisher`,
/// granted `caps`, from `source`.
pub fn hosted(
    app: &str,
    version: &str,
    publisher: &SecretKey,
    caps: Value,
    source: Option<zaun_community_protocol::command::object::BotSource>,
    update_url: Option<&str>,
) -> zaun_community_engine::HostedBot {
    use zaun_community_protocol::ids::{BotId, CommunityId, MemberId};
    let card = json!({
        "bot_id": BotId::random().unwrap(), "member_id": MemberId::random().unwrap(),
        "app_id": app, "name": "Ping", "version": version,
        "publisher": publisher_id(&publisher.public_key()), "signed": true,
        "kind": "hosted", "state": "enabled", "permissions": SEND.to_string(),
        "capabilities": caps, "installed_at": 1, "installed_by": null,
        "updated_at": 1, "granted_at": 1, "source": source,
    });
    zaun_community_engine::HostedBot {
        community: CommunityId::from_slice(&[5; 32]).unwrap(),
        card: serde_json::from_value(card).unwrap(),
        update_url: update_url.map(str::to_owned),
        pending_sha3: None,
    }
}
