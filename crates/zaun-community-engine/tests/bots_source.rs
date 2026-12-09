//! Bot sources (`BotCard.source`) and `[bots] install_policy`: the engine stores what the
//! host's verifier decides, consumes the catalog and history uploads, and enforces the policy
//! on every install and update, over the protocol and from the operator.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use std::sync::{Arc, Mutex};

use bot_kit::{dev_policy, install, manifest, net, package, upload};
use serde_json::{Value, json};
use support::{code, community, ok};
use zaun_community_engine::OperatorBotOp;
use zaun_community_engine::bot_policy::{BotPolicy, InstallPolicy};
use zaun_community_engine::bot_source::{PackageFacts, SourceFiles, SourceVerifier};
use zaun_community_protocol::command::object::{BotSource, SourceKind};
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::ids::PublisherId;

const SEND: u64 = 1 << 16 | 1;
const SIG: &str = "c2lnbmF0dXJl";

/// What the fake verifier saw: catalog bytes, signature, history bytes, package facts.
type Seen = Arc<Mutex<Vec<(Vec<u8>, String, Option<Vec<u8>>, PackageFacts)>>>;

/// Answers `third_party` for the catalog `b"good"`, `direct` for anything else.
struct Fake(Seen);

fn registry() -> PublisherId {
    PublisherId::from_slice(&[7; 32]).unwrap()
}

impl SourceVerifier for Fake {
    fn verify(&self, files: SourceFiles<'_>, package: &PackageFacts, _now: u64) -> BotSource {
        self.0.lock().unwrap().push((
            files.catalog.to_vec(),
            files.signature.to_owned(),
            files.history.map(<[u8]>::to_vec),
            package.clone(),
        ));
        if files.catalog == b"good" {
            BotSource {
                kind: SourceKind::ThirdParty,
                registry_id: Some(registry()),
                registry_name: Some("acme".into()),
            }
        } else {
            BotSource::direct()
        }
    }
}

fn setup(policy: BotPolicy) -> (support::Net, bot_kit::Files, Seen) {
    let (mut net, files) = net(policy);
    let seen = Seen::default();
    net.engine
        .set_source_verifier(Box::new(Fake(Arc::clone(&seen))));
    (net, files, seen)
}

fn signed(key: &SecretKey, version: &str, caps: Value) -> Vec<u8> {
    let app = "org.example.src";
    package(app, version, Some(key), &manifest(app, version, SEND, caps))
}

#[test]
fn an_install_without_source_is_direct_and_a_verified_one_is_recorded() {
    let (mut net, files, seen) = setup(BotPolicy::default());
    let mut f = community(&mut net, "src", 0);
    let ch = f.general;
    let key = SecretKey::generate().unwrap();
    let plain = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "1.0.0", json!({})),
        json!({}),
    ));
    assert_eq!(plain["source"], json!({"kind": "direct"}));
    assert!(
        seen.lock().unwrap().is_empty(),
        "no source, no verification"
    );
    ok(&f.owner.call(
        &mut net,
        "bot.remove",
        None,
        json!({"bot_id": plain["bot_id"]}),
    ));

    let pkg = signed(&key, "1.0.0", json!({}));
    let catalog = upload(&mut net, &files, &mut f.owner, ch, b"good");
    let history = upload(&mut net, &files, &mut f.owner, ch, b"history bytes");
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({"source": {"catalog": catalog, "signature": SIG, "history": history}}),
    ));
    assert_eq!(card["source"]["kind"], "third_party");
    assert_eq!(card["source"]["registry_name"], "acme");
    let calls = seen.lock().unwrap().clone();
    let (cat, sig, hist, facts) = &calls[0];
    assert_eq!((cat.as_slice(), sig.as_str()), (b"good".as_slice(), SIG));
    assert_eq!(hist.as_deref(), Some(b"history bytes".as_slice()));
    assert_eq!(facts.sha3, content_hash(&pkg));
    assert_eq!(
        (facts.app_id.as_str(), facts.version.as_str()),
        ("org.example.src", "1.0.0")
    );
    assert_eq!(
        facts.publisher,
        Some(zaun_community_protocol::crypto::publisher_id(
            &key.public_key()
        ))
    );
    // Every member sees the source on the card.
    let list = ok(&f.owner.call(&mut net, "bot.list", None, json!({})));
    assert_eq!(list["bots"][0]["source"]["kind"], "third_party");
    // The catalog and history uploads were consumed with the package.
    let again = install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&SecretKey::generate().unwrap(), "1.0.0", json!({})),
        json!({"source": {"catalog": catalog, "signature": SIG}}),
    );
    assert_eq!(code(&again), "NOT_FOUND");
}

#[test]
fn a_source_that_does_not_verify_is_direct_and_never_fails_the_install() {
    let (mut net, files, _) = setup(BotPolicy::default());
    let mut f = community(&mut net, "src", 0);
    let ch = f.general;
    let catalog = upload(&mut net, &files, &mut f.owner, ch, b"forged");
    let pkg = signed(&SecretKey::generate().unwrap(), "1.0.0", json!({}));
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({"source": {"catalog": catalog, "signature": SIG}}),
    ));
    assert_eq!(card["source"], json!({"kind": "direct"}));
}

#[test]
fn source_uploads_follow_the_package_rules() {
    let (mut net, files, _) = setup(dev_policy());
    let mut f = community(&mut net, "src", 1);
    let ch = f.general;
    let pkg = signed(&SecretKey::generate().unwrap(), "1.0.0", json!({}));
    // Another member's upload is not found (kept: the member may keep files here).
    let mut m = f.members.remove(0);
    let keep = json!({
        "set": [{ "target": { "t": "member", "c": m.member.unwrap() }, "allow":
            zaun_community_protocol::bits::Permissions::KEEP_FILES.bits().to_string(),
            "deny": "0" }],
        "remove": [],
    });
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), keep));
    let theirs = upload(&mut net, &files, &mut m, ch, b"good");
    let r = install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &pkg,
        json!({"source": {"catalog": theirs, "signature": SIG}}),
    );
    assert_eq!(code(&r), "NOT_FOUND");
    // The package attachment as the catalog, and a blank signature, are malformed.
    let id = upload(&mut net, &files, &mut f.owner, ch, &pkg);
    let r = f.owner.call(
        &mut net,
        "bot.install",
        None,
        json!({"package": id, "source": {"catalog": id, "signature": SIG}}),
    );
    assert_eq!(r["error"]["field"], "source.catalog");
    let cat = upload(&mut net, &files, &mut f.owner, ch, b"good");
    let r = f.owner.call(
        &mut net,
        "bot.install",
        None,
        json!({"package": id, "source": {"catalog": cat, "signature": " "}}),
    );
    assert_eq!(r["error"]["field"], "source.signature");
    // A catalog over 16 MiB is too large.
    let huge = upload(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &vec![b' '; (16 << 20) + 1],
    );
    let r = f.owner.call(
        &mut net,
        "bot.install",
        None,
        json!({"package": id, "source": {"catalog": huge, "signature": SIG}}),
    );
    assert_eq!(
        (code(&r), r["error"]["field"].as_str()),
        ("PAYLOAD_TOO_LARGE".to_owned(), Some("source.catalog"))
    );
    // A refused install keeps the uploads: the same ones install afterwards.
    let r = f.owner.call(
        &mut net,
        "bot.install",
        None,
        json!({"package": id, "source": {"catalog": cat, "signature": SIG}}),
    );
    assert_eq!(ok(&r)["source"]["kind"], "third_party");
}

#[test]
fn registries_policy_refuses_direct_installs_everywhere() {
    let policy = BotPolicy {
        install: InstallPolicy::Registries,
        ..BotPolicy::default()
    };
    let (mut net, files, _) = setup(policy);
    let mut f = community(&mut net, "src", 0);
    let ch = f.general;
    let key = SecretKey::generate().unwrap();
    let r = install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "1.0.0", json!({})),
        json!({}),
    );
    assert_eq!(code(&r), "FORBIDDEN");
    assert!(
        r["error"]["reason"].is_null(),
        "no new reason: older apps read it"
    );
    let forged = upload(&mut net, &files, &mut f.owner, ch, b"forged");
    let r = install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "1.0.0", json!({})),
        json!({"source": {"catalog": forged, "signature": SIG}}),
    );
    assert_eq!(code(&r), "FORBIDDEN");
    // The operator's file install is direct too.
    let c = f.genesis.community_id;
    let (r, _) = net.engine.operator_bot(
        c,
        OperatorBotOp::Install {
            package: signed(&key, "1.0.0", json!({})),
            source: None,
            grants: None,
            role_position: None,
        },
    );
    assert!(r.unwrap_err().message.contains("registries"));
    // A verified source, and a registry resolution from the operator, pass.
    let good = upload(&mut net, &files, &mut f.owner, ch, b"good");
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "1.0.0", json!({})),
        json!({"source": {"catalog": good, "signature": SIG}}),
    ));
    // An update without a verified source is refused; the bot keeps running.
    let id = upload(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "1.1.0", json!({})),
    );
    let r = f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    );
    assert_eq!(code(&r), "FORBIDDEN");
    let (r, _) = net.engine.operator_bot(
        c,
        OperatorBotOp::Update {
            bot: serde_json::from_value(card["bot_id"].clone()).unwrap(),
            package: signed(&key, "1.1.0", json!({})),
            source: Some(BotSource {
                kind: SourceKind::ThirdParty,
                registry_id: Some(registry()),
                registry_name: Some("acme".into()),
            }),
        },
    );
    assert_eq!(r.unwrap()["version"], "1.1.0");
}

#[test]
fn publishers_policy_lets_in_only_trusted_keys() {
    let trusted = SecretKey::generate().unwrap();
    let policy = BotPolicy {
        install: InstallPolicy::Publishers(vec![zaun_community_protocol::crypto::publisher_id(
            &trusted.public_key(),
        )]),
        allow_unsigned: true,
        ..BotPolicy::default()
    };
    let (mut net, files, _) = setup(policy);
    let mut f = community(&mut net, "src", 0);
    let ch = f.general;
    let other = SecretKey::generate().unwrap();
    let r = install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&other, "1.0.0", json!({})),
        json!({}),
    );
    assert_eq!(code(&r), "FORBIDDEN");
    let app = "org.example.src";
    let unsigned = package(app, "1.0.0", None, &manifest(app, "1.0.0", SEND, json!({})));
    assert_eq!(
        code(&install(
            &mut net,
            &files,
            &mut f.owner,
            ch,
            &unsigned,
            json!({})
        )),
        "FORBIDDEN"
    );
    ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&trusted, "1.0.0", json!({})),
        json!({}),
    ));
}

#[test]
fn an_update_sets_the_source_again_and_a_waiting_one_waits_with_its_source() {
    let (mut net, files, _) = setup(BotPolicy::default());
    let mut f = community(&mut net, "src", 0);
    let ch = f.general;
    let key = SecretKey::generate().unwrap();
    let good = upload(&mut net, &files, &mut f.owner, ch, b"good");
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "1.0.0", json!({})),
        json!({"source": {"catalog": good, "signature": SIG}}),
    ));
    assert_eq!(card["source"]["kind"], "third_party");
    let update = |net: &mut support::Net,
                  owner: &mut support::Client,
                  bytes: &[u8],
                  source: Option<&str>| {
        let id = upload(net, &files, owner, ch, bytes);
        let mut body = json!({"bot_id": card["bot_id"], "package": id});
        if let Some(content) = source {
            let cat = upload(net, &files, owner, ch, content.as_bytes());
            body["source"] = json!({"catalog": cat, "signature": SIG});
        }
        owner.call(net, "bot.update", None, body)
    };
    // An update without a source makes the source direct.
    let up = ok(&update(
        &mut net,
        &mut f.owner,
        &signed(&key, "1.1.0", json!({})),
        None,
    ));
    assert_eq!(up["source"], json!({"kind": "direct"}));
    // A wider update waits; the running version keeps its (direct) source until granted.
    let wider = signed(&key, "2.0.0", json!({"message_content": true}));
    let waiting = ok(&update(&mut net, &mut f.owner, &wider, Some("good")));
    assert_eq!(
        (waiting["state"].as_str(), waiting["version"].as_str()),
        (Some("pending_approval"), Some("1.1.0"))
    );
    assert_eq!(waiting["source"], json!({"kind": "direct"}));
    let granted = ok(&f.owner.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": card["bot_id"], "capabilities": {"message_content": true}}),
    ));
    assert_eq!(granted["version"], "2.0.0");
    assert_eq!(granted["source"]["kind"], "third_party");
}

#[test]
fn approving_a_waiting_update_checks_the_policy_in_force_now() {
    let (mut net, files, _) = setup(BotPolicy::default());
    let mut f = community(&mut net, "src", 0);
    let ch = f.general;
    let key = SecretKey::generate().unwrap();
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "1.0.0", json!({})),
        json!({}),
    ));
    let wider = upload(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        &signed(&key, "2.0.0", json!({"message_content": true})),
    );
    let waiting = ok(&f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": wider}),
    ));
    assert_eq!(waiting["state"], "pending_approval");
    // The operator restricts installs to registries while the (direct) update waits.
    net.config.bots = Some(BotPolicy {
        install: InstallPolicy::Registries,
        ..BotPolicy::default()
    });
    net.restart();
    net.engine.set_package_files(Box::new(files.clone()));
    f.owner.hello(&mut net, None);
    let grant = |net: &mut support::Net, owner: &mut support::Client, caps: Value| {
        owner.call(
            net,
            "bot.grant",
            None,
            json!({"bot_id": card["bot_id"], "capabilities": caps}),
        )
    };
    let refused = grant(&mut net, &mut f.owner, json!({"message_content": true}));
    assert_eq!(code(&refused), "FORBIDDEN", "{refused}");
    // Grants that do not activate the update still apply.
    let kept = ok(&grant(&mut net, &mut f.owner, json!({})));
    assert_eq!(
        (kept["state"].as_str(), kept["version"].as_str()),
        (Some("pending_approval"), Some("1.0.0"))
    );
}
