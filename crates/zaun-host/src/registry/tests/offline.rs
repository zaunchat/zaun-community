//! The badge source of app installs, verified offline: every forgery gives `direct`.

use serde_json::{Value, json};
use zaun_community_engine::bot_source::{PackageFacts, SourceFiles, SourceVerifier};
use zaun_community_protocol::command::object::{BotSource, SourceKind};
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::signed::{parse_package, verify_package};

use super::super::test_kit::{Bot, DAY, NOW, Reg, config, package, release};
use super::super::{BuiltinKeys, OfflineSources, Registries};
use super::tmp;

fn facts(bytes: &[u8]) -> PackageFacts {
    let v = verify_package(parse_package(bytes).unwrap(), false).unwrap();
    PackageFacts {
        sha3: content_hash(bytes),
        size: bytes.len() as u64,
        header_hash: v.header_hash,
        manifest_sha3: v.header.manifest_sha3,
        publisher: v.publisher,
        app_id: v.header.app_id,
        version: v.header.version,
    }
}

struct Case {
    reg: Reg,
    bot: Bot,
    verifier: OfflineSources,
}

fn case(name: &str, builtin: BuiltinKeys) -> Case {
    let root = tmp(name);
    let reg = Reg::new(&root, "acme");
    let bot = reg.bot(
        "org.acme.ping",
        &[("1.1.0", json!({})), ("1.0.0", json!({}))],
    );
    let verifier = OfflineSources::new(
        Registries::new(&config(&[&reg]), builtin),
        &root.join("seen.json"),
        None,
    );
    Case { reg, bot, verifier }
}

fn verify(
    c: &Case,
    catalog: &[u8],
    sig: &str,
    history: Option<&[u8]>,
    pkg: &[u8],
    now: u64,
) -> BotSource {
    let files = SourceFiles {
        catalog,
        signature: sig,
        history,
    };
    c.verifier.verify(files, &facts(pkg), now * 1000)
}

fn signed(c: &Case, serial: u64, extra: &Value) -> (Vec<u8>, String) {
    c.reg.sign(
        &c.reg
            .catalog_json(std::slice::from_ref(&c.bot), serial, NOW, extra),
    )
}

#[test]
fn a_listed_package_gets_its_registry_and_the_key_decides_the_mark() {
    let c = case("offline-ok", BuiltinKeys::default());
    let (cat, sig) = signed(&c, NOW, &json!({}));
    let latest = &c.bot.releases[0].1;
    let s = verify(&c, &cat, &sig, None, latest, NOW);
    assert_eq!(s.kind, SourceKind::ThirdParty);
    assert_eq!(s.registry_id, Some(c.reg.key.id().0));
    assert_eq!(s.registry_name.as_deref(), Some("acme"));
    // The same registry pinned as the built-in community key is Community.
    let c2 = case(
        "offline-community",
        BuiltinKeys {
            official: None,
            community: Some(Reg::new(&tmp("x"), "x").key),
        },
    );
    let (cat2, sig2) = signed(&c2, NOW, &json!({}));
    assert_eq!(
        verify(&c2, &cat2, &sig2, None, &c2.bot.releases[0].1, NOW).kind,
        SourceKind::ThirdParty
    );
    let c3 = case("offline-community-2", BuiltinKeys::default());
    let pinned = Registries::new(
        &config(&[&c3.reg]),
        BuiltinKeys {
            official: None,
            community: Some(c3.reg.key.clone()),
        },
    );
    let v3 = OfflineSources::new(pinned, &tmp("offline-community-3").join("seen.json"), None);
    let (cat3, sig3) = signed(&c3, NOW, &json!({}));
    let files = SourceFiles {
        catalog: &cat3,
        signature: &sig3,
        history: None,
    };
    assert_eq!(
        v3.verify(files, &facts(&c3.bot.releases[0].1), NOW * 1000)
            .kind,
        SourceKind::Community
    );
}

#[test]
fn an_older_version_needs_the_verified_history() {
    let c = case("offline-history", BuiltinKeys::default());
    let (cat, sig) = signed(&c, NOW, &json!({}));
    let old = &c.bot.releases[1].1;
    assert_eq!(verify(&c, &cat, &sig, None, old, NOW), BotSource::direct());
    let history = c.reg.history_bytes(&c.bot);
    assert_eq!(
        verify(&c, &cat, &sig, Some(&history), old, NOW).kind,
        SourceKind::ThirdParty
    );
    let mut tampered = history.clone();
    tampered.push(b' ');
    assert_eq!(
        verify(&c, &cat, &sig, Some(&tampered), old, NOW),
        BotSource::direct()
    );
}

#[test]
fn forged_badges_are_direct() {
    let c = case("offline-forged", BuiltinKeys::default());
    let (cat, sig) = signed(&c, NOW, &json!({}));
    let pkg = &c.bot.releases[0].1;
    // Signed by another key while naming this registry's id.
    let other = Reg::new(&tmp("offline-forger"), "acme");
    let forged_sig = other.sign(&serde_json::from_slice(&cat).unwrap()).1;
    assert_eq!(
        verify(&c, &cat, &forged_sig, None, pkg, NOW),
        BotSource::direct()
    );
    // A garbled signature.
    assert_eq!(
        verify(&c, &cat, "AAAA", None, pkg, NOW),
        BotSource::direct()
    );
    // A registry this host does not configure.
    let stranger = Reg::new(&tmp("offline-stranger"), "stranger");
    let theirs =
        stranger.sign(&stranger.catalog_json(std::slice::from_ref(&c.bot), NOW, NOW, &json!({})));
    assert_eq!(
        verify(&c, &theirs.0, &theirs.1, None, pkg, NOW),
        BotSource::direct()
    );
    // A package the catalog does not list (same app and version, another key).
    let unlisted = package(
        "org.acme.ping",
        "1.1.0",
        &SecretKey::generate().unwrap(),
        json!({}),
    );
    assert_eq!(
        verify(&c, &cat, &sig, None, &unlisted, NOW),
        BotSource::direct()
    );
    // An expired catalog.
    assert_eq!(
        verify(&c, &cat, &sig, None, pkg, NOW + 31 * DAY),
        BotSource::direct()
    );
}

#[test]
fn a_rolled_back_catalog_is_direct() {
    let c = case("offline-rollback", BuiltinKeys::default());
    let pkg = &c.bot.releases[0].1;
    let (new, new_sig) = signed(&c, NOW + 10, &json!({}));
    let (old, old_sig) = signed(&c, NOW + 5, &json!({}));
    assert_eq!(
        verify(&c, &new, &new_sig, None, pkg, NOW + 20).kind,
        SourceKind::ThirdParty
    );
    assert_eq!(
        verify(&c, &old, &old_sig, None, pkg, NOW + 20),
        BotSource::direct()
    );
    // The same serial with other bytes.
    let mut other = new.clone();
    other.push(b'\n');
    let other_sig = zaun_registry::signing::sign_catalog(&c.reg.secret, &other).unwrap();
    assert_eq!(
        verify(&c, &other, &other_sig, None, pkg, NOW + 20),
        BotSource::direct()
    );
}

#[test]
fn a_revoked_key_is_direct() {
    let root = tmp("offline-revoked");
    let reg = Reg::new(&root, "acme");
    let app = "org.acme.ping";
    let old_key = SecretKey::generate().unwrap();
    let old = package(app, "1.0.0", &old_key, json!({}));
    let new = package(app, "2.0.0", &reg.publisher, json!({}));
    let mut new_rel = release(app, &new);
    new_rel["key_changed"] = json!(true);
    let bot = Bot {
        app_id: app.into(),
        releases: vec![(new_rel, new), (release(app, &old), old.clone())],
    };
    let revoked_id = zaun_registry::spec::KeyId(zaun_community_protocol::crypto::publisher_id(
        &old_key.public_key(),
    ));
    let extra = json!({"revoked_keys": [{"id": revoked_id.to_string(), "revoked": "2027-01-10"}]});
    let (cat, sig) = reg.sign(&reg.catalog_json(std::slice::from_ref(&bot), NOW, NOW, &extra));
    let c = Case {
        verifier: OfflineSources::new(
            Registries::new(&config(&[&reg]), BuiltinKeys::default()),
            &root.join("seen.json"),
            None,
        ),
        reg,
        bot,
    };
    let history = c.reg.history_bytes(&c.bot);
    assert_eq!(
        verify(&c, &cat, &sig, Some(&history), &old, NOW),
        BotSource::direct()
    );
    assert_eq!(
        verify(&c, &cat, &sig, None, &c.bot.releases[0].1, NOW).kind,
        SourceKind::ThirdParty
    );
}
