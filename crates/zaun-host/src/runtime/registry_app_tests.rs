//! End to end for installs from the app (`integration.md` section 5): the owner uploads the
//! package, the catalog and the history over the fake SimpleX port, then sends `bot.install`
//! or `bot.update` with `source`. The real [`OfflineSources`] decides the badge source on a
//! real engine.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use zaun_community_engine::bot_policy::{BotPolicy, InstallPolicy};
use zaun_community_engine::clock::Clock;
use zaun_community_engine::{CreationPolicy, EngineConfig};
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::AttachmentId;

use super::Pipeline;
use super::fakes::Call;
use super::test_owner::{FRIEND, Owner, POLLS, STEP, open_community};
use crate::registry::test_kit::{Bot, Fixed, NOW, Reg};
use crate::registry::{BuiltinKeys, OfflineSources, Registries};
use crate::transport::TransportEvent;

const APP: &str = "org.acme.ping";
const OTHER: &str = "org.acme.echo";

struct App {
    owner: Owner,
    general: String,
    dir: PathBuf,
    item: i64,
    /// The catalog attachment of the last [`App::send`].
    catalog: Option<AttachmentId>,
    _pipeline: Pipeline,
}

fn root(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/registry-app")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A host whose engine reads uploads from `dir` and verifies sources with `reg`'s key.
fn app(dir: &Path, policy: BotPolicy, reg: &Reg) -> App {
    let config = EngineConfig {
        creation: CreationPolicy::Open,
        bots: Some(policy),
        attachments: Some(zaun_community_engine::AttachmentLimits::default()),
        ..EngineConfig::default()
    };
    let clock: Arc<dyn Clock> = Arc::new(Fixed(NOW + 60));
    let registries = Registries::new(
        &crate::registry::test_kit::config(&[reg]),
        BuiltinKeys::default(),
    );
    let sources = OfflineSources::new(registries, &dir.join("registry-seen.json"), None);
    let files = crate::files::Files::new(dir);
    let (pipeline, owner, _, general) = open_community(dir, config, clock, move |engine| {
        engine.set_package_files(Box::new(crate::bots::AttachmentPackages(files)));
        engine.set_source_verifier(Box::new(sources));
    });
    App {
        owner,
        general,
        dir: dir.to_owned(),
        item: 100,
        catalog: None,
        _pipeline: pipeline,
    }
}

impl App {
    /// Uploads `bytes` the way an app does: `attachment.upload`, then the file over SimpleX.
    fn upload(&mut self, bytes: &[u8]) -> AttachmentId {
        let body = self.owner.call(
            "attachment.upload",
            Some(&self.general.clone()),
            json!({"name": "file.bin", "size": bytes.len(), "mime": "application/octet-stream",
                "sha3_256": zaun_community_protocol::b64::encode(&content_hash(bytes)), "keep": true}),
        );
        let id: AttachmentId = serde_json::from_value(body["attachment_id"].clone()).unwrap();
        self.item += 1;
        let item = self.item;
        self.owner
            .events
            .send(TransportEvent::FileOffered {
                friend: FRIEND,
                item,
                caption: caption(id),
                size: bytes.len() as u64,
            })
            .unwrap();
        // The host asks to receive it before it may arrive.
        let mut asked = false;
        for _ in 0..POLLS {
            match self.owner.calls.recv_timeout(STEP) {
                Ok(Call::Receive(FRIEND, i)) if i == item => {
                    asked = true;
                    break;
                }
                Ok(Call::Send(..)) | Ok(_) | Err(_) => {}
            }
        }
        assert!(asked, "the host never asked for the upload");
        let path = self.dir.join(format!("incoming-{item}"));
        std::fs::write(&path, bytes).unwrap();
        self.owner
            .events
            .send(TransportEvent::FileArrived {
                friend: FRIEND,
                item,
                path,
            })
            .unwrap();
        id
    }

    /// Sends `kind` and returns the whole response, refused or not.
    fn raw(&mut self, kind: &str, body: &Value) -> Value {
        let rid = json!(self.owner.send(kind, None, body));
        for _ in 0..POLLS {
            if let Some(i) = self
                .owner
                .responses
                .iter()
                .position(|r| r["request_id"] == rid)
            {
                return self.owner.responses.remove(i);
            }
            self.owner.pump(STEP);
        }
        panic!("no response to {kind}");
    }

    /// Uploads `package`, `catalog` and `history`, then sends `kind` with them as `source`.
    fn send(
        &mut self,
        kind: &str,
        bot: Option<&Value>,
        package: &[u8],
        catalog: &[u8],
        signature: &str,
        history: Option<&[u8]>,
    ) -> Value {
        // Uploads count against the owner's budget (10 a minute) and the clock is fixed, so a
        // test makes at most ten.
        let pkg = self.upload(package);
        let cat = self.upload(catalog);
        self.catalog = Some(cat);
        let hist = history.map(|h| self.upload(h));
        let mut source = json!({"catalog": cat, "signature": signature});
        if let Some(h) = hist {
            source["history"] = json!(h);
        }
        let mut body = json!({"package": pkg, "source": source});
        if let Some(b) = bot {
            body["bot_id"] = b.clone();
        }
        self.raw(kind, &body)
    }
}

/// A registry listing `APP` 1.2.0, 1.1.0 and 1.0.0 (only 1.2.0 in `latest`) and `OTHER`.
/// Catalog entries are sorted by app id, so `OTHER` goes first.
fn registry(dir: &Path) -> (Reg, Bot, Bot) {
    let reg = Reg::new(dir, "acme");
    let ping = reg.bot(
        APP,
        &[
            ("1.2.0", json!({})),
            ("1.1.0", json!({})),
            ("1.0.0", json!({})),
        ],
    );
    let echo = reg.bot(OTHER, &[("1.0.0", json!({}))]);
    (reg, ping, echo)
}

#[test]
fn app_installs_and_updates_carry_a_verified_source() {
    let dir = root("a");
    let (reg, ping, echo) = registry(&dir.join("regs"));
    let (catalog, sig) = reg.publish(&[echo.clone(), ping.clone()], NOW, NOW, &json!({}));
    let history = reg.history_bytes(&ping);
    let mut a = app(&dir, BotPolicy::default(), &reg);

    // 1.0.0 is not in `latest`: the verified history lists it.
    let v100 = &ping.releases[2].1;
    let installed = a.send("bot.install", None, v100, &catalog, &sig, Some(&history));
    assert_eq!(installed["ok"], true, "{installed}");
    let card = &installed["body"];
    assert_eq!(card["version"], "1.0.0");
    assert_eq!(card["source"]["kind"], "third_party", "{card}");
    assert_eq!(card["source"]["registry_name"], "acme");
    assert_eq!(card["source"]["registry_id"], reg.key.id().to_string());

    // An update to 1.1.0, also from the history.
    let v110 = &ping.releases[1].1;
    let bot = card["bot_id"].clone();
    let updated = a.send(
        "bot.update",
        Some(&bot),
        v110,
        &catalog,
        &sig,
        Some(&history),
    );
    assert_eq!(updated["ok"], true, "{updated}");
    assert_eq!(updated["body"]["version"], "1.1.0");
    assert_eq!(updated["body"]["source"]["kind"], "third_party");

    // The catalog upload was consumed: with a fresh package it is not found.
    let pkg = a.upload(&echo.releases[0].1);
    let cat = a.catalog.unwrap();
    let again = a.raw(
        "bot.install",
        &json!({"package": pkg, "source": {"catalog": cat, "signature": sig}}),
    );
    assert_eq!(again["error"]["code"], "NOT_FOUND", "{again}");
}

#[test]
fn a_tampered_signature_installs_as_direct() {
    let dir = root("c");
    let (reg, ping, echo) = registry(&dir.join("regs"));
    let (catalog, sig) = reg.publish(&[echo.clone(), ping], NOW, NOW, &json!({}));
    let mut a = app(&dir, BotPolicy::default(), &reg);
    let mut bad = sig.into_bytes();
    let last = bad.len() - 2;
    bad[last] = if bad[last] == b'A' { b'B' } else { b'A' };
    let bad = String::from_utf8(bad).unwrap();
    let direct = a.send(
        "bot.install",
        None,
        &echo.releases[0].1,
        &catalog,
        &bad,
        None,
    );
    assert_eq!(direct["ok"], true, "{direct}");
    assert_eq!(direct["body"]["source"], json!({"kind": "direct"}));
}

#[test]
fn the_registries_policy_refuses_an_app_source_that_does_not_verify() {
    let dir = root("b");
    let (reg, ping, _) = registry(&dir.join("regs"));
    let (catalog, sig) = reg.publish(std::slice::from_ref(&ping), NOW, NOW, &json!({}));
    let policy = BotPolicy {
        install: InstallPolicy::Registries,
        ..BotPolicy::default()
    };
    let mut a = app(&dir, policy, &reg);
    let latest = &ping.releases[0].1;
    // The package of another registry's catalog is not listed: refused.
    let other = Reg::new(&dir.join("regs"), "other");
    let (foreign, foreign_sig) = other.publish(&[], NOW, NOW, &json!({}));
    let refused = a.send("bot.install", None, latest, &foreign, &foreign_sig, None);
    assert_eq!(refused["error"]["code"], "FORBIDDEN", "{refused}");
    // The real catalog lets it in.
    let ok = a.send("bot.install", None, latest, &catalog, &sig, None);
    assert_eq!(ok["ok"], true, "{ok}");
    assert_eq!(ok["body"]["source"]["kind"], "third_party");
}
