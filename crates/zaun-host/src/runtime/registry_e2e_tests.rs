//! End to end through the control handler and a real engine: install by app id from a
//! registry, the update check, an update that asks for more (`pending_approval`), rollback,
//! publisher and version refusals, `install_policy`, and the automatic update round.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use zaun_community_engine::bot_policy::{BotPolicy, InstallPolicy};
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::CommunityId;

use super::Pipeline;
use super::test_owner::{Owner, open_community};
use crate::bots::EngineBotControl;
use crate::control::{BotControl, BotRequest, Find};
use crate::log::{Level, Logger};
use crate::registry::BuiltinKeys;
use crate::registry::test_kit::{NOW, Reg, client, package};

const APP: &str = "org.acme.ping";

struct Host {
    ctl: EngineBotControl,
    c: String,
    dir: PathBuf,
    _pipeline: Pipeline,
    _owner: Owner,
}

fn host(name: &str, policy: BotPolicy, reg: &Reg) -> Host {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/registry-e2e")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = EngineConfig {
        creation: CreationPolicy::Open,
        bots: Some(policy.clone()),
        ..EngineConfig::default()
    };
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let (pipeline, owner, c, _): (Pipeline, Owner, CommunityId, String) =
        open_community(&dir, config, clock, |_| {});
    let registry = client(
        &[reg],
        BuiltinKeys::default(),
        &dir.join("registry-seen.json"),
        NOW,
    );
    let ctl = EngineBotControl::new(
        pipeline.admin().unwrap(),
        false,
        None,
        Some(Arc::new(registry)),
        policy,
    );
    Host {
        ctl,
        c: c.to_b64(),
        dir,
        _pipeline: pipeline,
        _owner: owner,
    }
}

impl Host {
    fn install(&self, source: &str, find: Find) -> Value {
        self.ctl.handle(BotRequest::Install {
            community: self.c.clone(),
            source: source.into(),
            grant: None,
            find,
        })
    }

    fn update(&self, source: Option<String>, check: bool) -> Value {
        self.ctl.handle(BotRequest::Update {
            community: self.c.clone(),
            bot: Some(APP.into()),
            source,
            check,
            sha3: None,
        })
    }

    fn info(&self) -> Value {
        self.ctl.handle(BotRequest::Info {
            community: self.c.clone(),
            bot: APP.into(),
        })
    }

    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }
}

fn error(v: &Value) -> &str {
    v["error"]
        .as_str()
        .unwrap_or_else(|| panic!("not refused: {v}"))
}

#[test]
fn install_check_update_and_every_refusal() {
    let reg = Reg::new(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/registry-e2e/regs-a"),
        "acme",
    );
    let v1 = reg.bot(APP, &[("1.0.0", json!({}))]);
    reg.publish(std::slice::from_ref(&v1), NOW, NOW, &json!({}));
    // Bots may reach any host, so an update asking for a new one waits for the owner (within
    // a ceiling without it, the engine would apply it at once).
    let any_network = BotPolicy {
        any_network: true,
        ..BotPolicy::default()
    };
    let h = host("a", any_network, &reg);

    let card = h.install(APP, Find::default());
    assert!(card.get("error").is_none(), "{card}");
    assert_eq!(card["version"], "1.0.0");
    assert_eq!(card["source"]["kind"], "third_party");
    assert_eq!(card["source"]["registry_name"], "acme");
    assert_eq!(card["registry"], "acme");
    let found = h.ctl.handle(BotRequest::Search {
        registry: None,
        query: "PONG".into(),
    });
    assert_eq!(found["bots"][0]["app_id"], APP);
    assert_eq!(found["bots"][0]["mark"], "third_party");

    // 1.1.0 reaches a new internet host.
    let v2 = reg.bot(
        APP,
        &[
            ("1.1.0", json!({"network": ["api.acme.example"]})),
            ("1.0.0", json!({})),
        ],
    );
    let v2 = crate::registry::test_kit::Bot {
        releases: vec![v2.releases[0].clone(), v1.releases[0].clone()],
        ..v2
    };
    reg.publish(std::slice::from_ref(&v2), NOW + 10, NOW, &json!({}));
    let report = h.update(None, true);
    let entry = &report["bots"][0];
    assert_eq!(entry["update"]["version"], "1.1.0", "{report}");
    assert_eq!(
        entry["update"]["beyond_grants"],
        json!(["network:api.acme.example"])
    );
    assert_eq!(h.info()["version"], "1.0.0", "a check changes nothing");

    // Applying it: it asks for more, so it waits for the owner.
    let waiting = h.update(None, false);
    assert_eq!(waiting["state"], "pending_approval", "{waiting}");
    assert_eq!(waiting["version"], "1.0.0");
    assert_eq!(
        waiting["requested"]["capabilities"]["network"],
        json!(["api.acme.example"])
    );

    // The registry serves an older catalog: a rollback.
    reg.publish(std::slice::from_ref(&v1), NOW + 5, NOW, &json!({}));
    assert!(error(&h.update(None, false)).contains("serial"));

    // A lower version, and another publisher's package, from files.
    let lower = h.file(
        "lower.zbot",
        &package(APP, "0.9.0", &reg.publisher, json!({})),
    );
    assert!(error(&h.update(Some(lower), false)).contains("stale_revision"));
    let forged = h.file(
        "forged.zbot",
        &package(APP, "3.0.0", &SecretKey::generate().unwrap(), json!({})),
    );
    assert!(error(&h.update(Some(forged), false)).contains("publisher"));

    // A file with the wrong --sha3 is refused before anything is installed.
    let other = h.file(
        "other.zbot",
        &package("org.acme.other", "1.0.0", &reg.publisher, json!({})),
    );
    let wrong = Find {
        sha3: Some("00".repeat(32)),
        ..Find::default()
    };
    assert!(error(&h.install(&other, wrong)).contains("SHA3-256"));
    // The right one installs, as `direct`.
    let digest = crate::registry::test_kit::sha3_hex(&std::fs::read(&other).unwrap());
    let direct = h.install(
        &other,
        Find {
            sha3: Some(digest.clone()),
            ..Find::default()
        },
    );
    assert_eq!(direct["source"], json!({"kind": "direct"}), "{direct}");
    assert_eq!(direct["sha3_hex"], digest, "the digest is printed");
}

#[test]
fn the_automatic_round_applies_within_grants_and_waits_for_more() {
    let reg = Reg::new(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/registry-e2e/regs-b"),
        "acme",
    );
    let base = reg.bot(APP, &[("1.0.0", json!({}))]);
    reg.publish(std::slice::from_ref(&base), NOW, NOW, &json!({}));
    let h = host("b", BotPolicy::default(), &reg);
    assert_eq!(h.install(APP, Find::default())["version"], "1.0.0");
    let log = Logger::new(Level::Off);
    let mut sent = Vec::new();

    let within = reg.bot(APP, &[("1.1.0", json!({}))]);
    let both = crate::registry::test_kit::Bot {
        releases: vec![within.releases[0].clone(), base.releases[0].clone()],
        ..within
    };
    reg.publish(std::slice::from_ref(&both), NOW + 1, NOW, &json!({}));
    // The round re-reads the catalog to apply: a release other than the checked one is not
    // applied.
    let bot = h.ctl.hosted().unwrap().remove(0);
    let other = zaun_registry::spec::Sha3Hex::from_bytes(&[7; 32]);
    let refused = h.ctl.apply(&bot, Some(&other));
    assert!(
        error(&refused).contains("changed since the check"),
        "{refused}"
    );
    assert_eq!(h.info()["version"], "1.0.0");
    // Off: nothing changes.
    h.ctl.update_round(false, &mut sent, log);
    assert_eq!(h.info()["version"], "1.0.0");
    // Within grants: applied.
    h.ctl.update_round(true, &mut sent, log);
    let card = h.info();
    assert_eq!(
        (card["version"].as_str(), card["state"].as_str()),
        (Some("1.1.0"), Some("enabled"))
    );
    assert_eq!(card["source"]["kind"], "third_party");

    // An advisory covers the next release: not applied.
    let wider = reg.bot(APP, &[("1.2.0", json!({"message_content": true}))]);
    let all = crate::registry::test_kit::Bot {
        releases: vec![
            wider.releases[0].clone(),
            both.releases[0].clone(),
            base.releases[0].clone(),
        ],
        ..wider
    };
    let advisory = json!({"advisories": [{"id": "ZBA-2027-0002", "published": "2027-01-10", "severity": "medium",
        "summary": "Breaks replies.", "affected": [{"app_id": APP, "introduced": "1.2.0"}]}]});
    reg.publish(std::slice::from_ref(&all), NOW + 2, NOW, &advisory);
    h.ctl.update_round(true, &mut sent, log);
    assert_eq!(h.info()["version"], "1.1.0");
    // Without the advisory it asks for more: it waits in pending_approval, still on 1.1.0.
    reg.publish(std::slice::from_ref(&all), NOW + 3, NOW, &json!({}));
    h.ctl.update_round(true, &mut sent, log);
    let card = h.info();
    assert_eq!(
        (card["version"].as_str(), card["state"].as_str()),
        (Some("1.1.0"), Some("pending_approval"))
    );
    assert_eq!(sent.len(), 2);
    // The waiting update is not sent again.
    h.ctl.update_round(true, &mut sent, log);
    assert_eq!(sent.len(), 2);
}

#[test]
fn install_policy_registries_refuses_files_and_urls() {
    let reg = Reg::new(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/registry-e2e/regs-c"),
        "acme",
    );
    let bot = reg.bot(APP, &[("1.0.0", json!({}))]);
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    let policy = BotPolicy {
        install: InstallPolicy::Registries,
        ..BotPolicy::default()
    };
    let h = host("c", policy, &reg);
    let file = h.file("ping.zbot", &bot.releases[0].1);
    assert!(error(&h.install(&file, Find::default())).contains("install_policy"));
    assert_eq!(
        h.install(APP, Find::default())["source"]["kind"],
        "third_party"
    );
}
