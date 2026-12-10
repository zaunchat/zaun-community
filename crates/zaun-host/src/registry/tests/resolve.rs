//! Installs and updates resolved through a registry: every refusal, in order.

use serde_json::json;
use zaun_community_protocol::command::object::SourceKind;
use zaun_community_protocol::crypto::SecretKey;

use super::super::BuiltinKeys;
use super::super::resolve::{self, Want};
use super::super::test_kit::{Bot, DAY, NOW, Reg, client, hosted, package, package_for, release};
use super::tmp;

const APP: &str = "org.acme.ping";

fn want(version: Option<&str>) -> Want {
    Want {
        app_id: APP.into(),
        version: version.map(str::to_owned),
        ..Want::default()
    }
}

fn setup(name: &str) -> (std::path::PathBuf, Reg, Bot) {
    let root = tmp(name);
    let reg = Reg::new(&root, "acme");
    let bot = reg.bot(
        APP,
        &[
            ("1.2.0-beta.1", json!({})),
            ("1.1.0", json!({})),
            ("1.0.0", json!({})),
        ],
    );
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    (root, reg, bot)
}

#[test]
fn the_newest_release_installs_with_its_source() {
    let (root, reg, bot) = setup("resolve-ok");
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let got = resolve::install(&c, &want(None), None).unwrap();
    assert_eq!(got.release.version.as_str(), "1.1.0");
    assert_eq!(got.package, bot.releases[1].1);
    assert_eq!(got.source.kind, SourceKind::ThirdParty);
    assert_eq!(got.source.registry_id, Some(reg.key.id().0));
    let pre = resolve::install(
        &c,
        &Want {
            prerelease: true,
            ..want(None)
        },
        None,
    )
    .unwrap();
    assert_eq!(pre.release.version.as_str(), "1.2.0-beta.1");
    // A version not in `latest` comes from the verified history.
    let old = resolve::install(&c, &want(Some("1.0.0")), None).unwrap();
    assert_eq!(old.package, bot.releases[2].1);
    assert!(
        resolve::install(&c, &want(Some("0.9.0")), None)
            .unwrap_err()
            .contains("no org.acme.ping 0.9.0")
    );
    // A package already downloaded is used when its digest is the release's.
    let cached = resolve::install(&c, &want(None), Some(&bot.releases[1].1)).unwrap();
    assert_eq!(cached.package, bot.releases[1].1);
    // The serial was recorded.
    let seen = std::fs::read_to_string(root.join("seen.json")).unwrap();
    assert!(seen.contains(&reg.key.id().to_string()));
}

#[test]
fn a_bad_signature_or_another_key_is_refused() {
    let (root, reg, bot) = setup("resolve-sig");
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let other = Reg::new(&root, "other");
    let (bytes, _) = reg.sign(&reg.catalog_json(std::slice::from_ref(&bot), NOW, NOW, &json!({})));
    let forged = other.sign(&serde_json::from_slice(&bytes).unwrap()).1;
    reg.write(&bytes, &forged);
    let e = resolve::install(&c, &want(None), None).unwrap_err();
    assert!(e.contains("does not verify under the pinned key"), "{e}");
    // A catalog signed by the other registry for itself, served at this registry's place.
    let (theirs, sig) =
        other.sign(&other.catalog_json(std::slice::from_ref(&bot), NOW, NOW, &json!({})));
    reg.write(&theirs, &sig);
    let e = resolve::install(&c, &want(None), None).unwrap_err();
    assert!(e.contains("signature"), "{e}");
}

#[test]
fn a_rolled_back_or_expired_catalog_is_refused() {
    let (root, reg, bot) = setup("resolve-rollback");
    let seen = root.join("seen.json");
    let c = client(&[&reg], BuiltinKeys::default(), &seen, NOW + 100);
    reg.publish(std::slice::from_ref(&bot), NOW + 10, NOW, &json!({}));
    resolve::install(&c, &want(None), None).unwrap();
    reg.publish(std::slice::from_ref(&bot), NOW + 5, NOW, &json!({}));
    let e = resolve::install(&c, &want(None), None).unwrap_err();
    assert!(
        e.contains("E-CATALOG-SERIAL: ") && e.contains("serial"),
        "the code leads: {e}"
    );
    // Expired: installs are refused, with the date.
    let late = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen2.json"),
        NOW + 31 * DAY,
    );
    let e = resolve::install(&late, &want(None), None).unwrap_err();
    assert!(
        e.contains("E-CATALOG-EXPIRED: ") && e.contains("expired"),
        "{e}"
    );
}

#[test]
fn a_package_that_does_not_match_its_release_is_refused() {
    let (root, reg, _) = setup("resolve-sha3");
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let swapped = package(
        APP,
        "1.1.0",
        &reg.publisher,
        json!({"message_content": true}),
    );
    std::fs::write(reg.dir.join(format!("packages/{APP}-1.1.0.zbot")), swapped).unwrap();
    let e = resolve::install(&c, &want(None), None).unwrap_err();
    assert!(e.contains("size and SHA3-256") || e.contains("over"), "{e}");
}

#[test]
fn a_catalog_that_understates_the_manifest_is_refused() {
    let root = tmp("resolve-manifest");
    let reg = Reg::new(&root, "acme");
    let mut bot = reg.bot(APP, &[("1.0.0", json!({"message_content": true}))]);
    // The digests are the package's; only the manifest JSON hides what it asks for.
    bot.releases[0].0["manifest"]["capabilities"] = json!({});
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let e = resolve::install(&c, &want(None), None).unwrap_err();
    assert!(e.contains("does not match its catalog release"), "{e}");
}

#[test]
fn yanked_revoked_and_unsupported_releases_are_refused() {
    let root = tmp("resolve-refusals");
    let reg = Reg::new(&root, "acme");
    let revoked_key = SecretKey::generate().unwrap();
    let p3 = package_for(
        APP,
        "3.0.0",
        &reg.publisher,
        json!({}),
        "zaun:bot/bot@9.0.0",
    );
    let p2 = package(APP, "2.0.0", &reg.publisher, json!({}));
    let p1 = package(APP, "1.0.0", &revoked_key, json!({}));
    let mut yanked = release(APP, &p2);
    yanked["yanked"] = json!("crashes on start");
    let mut r3 = release(APP, &p3);
    r3["key_changed"] = json!(false);
    let bot = Bot {
        app_id: APP.into(),
        releases: vec![(r3, p3), (yanked, p2), (release(APP, &p1), p1)],
    };
    let rid = zaun_registry::spec::KeyId(zaun_community_protocol::crypto::publisher_id(
        &revoked_key.public_key(),
    ));
    let extra = json!({"revoked_keys": [{"id": rid.to_string(), "revoked": "2027-01-10"}]});
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &extra);
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let e = resolve::install(&c, &want(None), None).unwrap_err();
    assert!(e.contains("built for zaun:bot/bot@9.0.0"), "{e}");
    let e = resolve::install(&c, &want(Some("2.0.0")), None).unwrap_err();
    assert!(e.contains("yanked (crashes on start)"), "{e}");
    let ok = resolve::install(
        &c,
        &Want {
            yank_confirmed: true,
            ..want(Some("2.0.0"))
        },
        None,
    )
    .unwrap();
    assert_eq!(ok.release.version.as_str(), "2.0.0");
    let e = resolve::install(&c, &want(Some("1.0.0")), None).unwrap_err();
    assert!(e.contains("revoked"), "{e}");
}

#[test]
fn two_registries_listing_one_app_need_a_choice() {
    let root = tmp("resolve-two");
    let (a, b) = (Reg::new(&root, "alpha"), Reg::new(&root, "beta"));
    for r in [&a, &b] {
        let bot = r.bot(APP, &[("1.0.0", json!({}))]);
        r.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    }
    let c = client(
        &[&a, &b],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let e = resolve::install(&c, &want(None), None).unwrap_err();
    assert!(
        e.contains("listed by alpha and beta; pick one with --registry"),
        "{e}"
    );
    let got = resolve::install(
        &c,
        &Want {
            registry: Some("beta".into()),
            ..want(None)
        },
        None,
    )
    .unwrap();
    assert_eq!(got.registry, "beta");
    let e = resolve::install(
        &c,
        &Want {
            app_id: "org.acme.none".into(),
            ..want(None)
        },
        None,
    )
    .unwrap_err();
    assert!(
        e.contains("no configured registry lists org.acme.none"),
        "{e}"
    );
}

#[test]
fn updates_need_the_same_key_a_higher_version_and_no_key_change() {
    let (root, reg, _) = setup("resolve-update");
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let source = Some(c.registries.source(&c.registries.list()[0]));
    let bot = hosted(
        APP,
        "1.0.0",
        &reg.publisher,
        json!({}),
        source.clone(),
        None,
    );
    let got = resolve::update(&c, &bot).unwrap();
    assert_eq!(got.release.version.as_str(), "1.1.0");
    // A pre-release runs now: the newer pre-release is the update.
    let pre = hosted(
        APP,
        "1.1.0-rc.1",
        &reg.publisher,
        json!({}),
        source.clone(),
        None,
    );
    assert_eq!(
        resolve::update(&c, &pre).unwrap().release.version.as_str(),
        "1.2.0-beta.1"
    );
    let current = hosted(
        APP,
        "1.1.0",
        &reg.publisher,
        json!({}),
        source.clone(),
        None,
    );
    assert!(
        resolve::update(&c, &current)
            .unwrap_err()
            .contains("up to date")
    );
    let stranger = hosted(
        APP,
        "1.0.0",
        &SecretKey::generate().unwrap(),
        json!({}),
        source.clone(),
        None,
    );
    assert!(
        resolve::update(&c, &stranger)
            .unwrap_err()
            .contains("another key")
    );
    // Found through `update_url` when it names a configured registry; else refused.
    let url = reg.config().url.to_string();
    let by_url = hosted(APP, "1.0.0", &reg.publisher, json!({}), None, Some(&url));
    assert_eq!(resolve::update(&c, &by_url).unwrap().registry, "acme");
    let file = hosted(
        APP,
        "1.0.0",
        &reg.publisher,
        json!({}),
        None,
        Some("https://elsewhere.example/catalog.json"),
    );
    assert!(
        resolve::update(&c, &file)
            .unwrap_err()
            .contains("is not one")
    );
}

#[test]
fn a_key_change_is_never_an_update() {
    let root = tmp("resolve-key-change");
    let reg = Reg::new(&root, "acme");
    let new_key = SecretKey::generate().unwrap();
    let p2 = package(APP, "2.0.0", &new_key, json!({}));
    let mut r2 = release(APP, &p2);
    r2["key_changed"] = json!(true);
    let p1 = package(APP, "1.0.0", &reg.publisher, json!({}));
    let bot = Bot {
        app_id: APP.into(),
        releases: vec![(r2, p2), (release(APP, &p1), p1)],
    };
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let source = Some(c.registries.source(&c.registries.list()[0]));
    let installed = hosted(APP, "1.0.0", &reg.publisher, json!({}), source, None);
    assert!(
        resolve::update(&c, &installed)
            .unwrap_err()
            .contains("needs a new install")
    );
}

#[test]
fn a_release_for_a_newer_host_gives_way_to_one_this_host_runs() {
    let root = tmp("resolve-newer-world");
    let reg = Reg::new(&root, "acme");
    let p3 = package_for(
        APP,
        "2.0.0",
        &reg.publisher,
        json!({}),
        "zaun:bot/bot@0.7.0",
    );
    let p2 = package(APP, "1.1.0", &reg.publisher, json!({}));
    let p1 = package(APP, "1.0.0", &reg.publisher, json!({}));
    let bot = Bot {
        app_id: APP.into(),
        releases: vec![
            (release(APP, &p3), p3),
            (release(APP, &p2), p2.clone()),
            (release(APP, &p1), p1),
        ],
    };
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    // The newest release this host runs installs, and the operator is told why.
    let got = resolve::install(&c, &want(None), None).unwrap();
    assert_eq!(got.release.version.as_str(), "1.1.0");
    assert_eq!(got.package, p2);
    assert_eq!(
        got.notes,
        [
            "org.acme.ping 2.0.0 is built for zaun:bot/bot@0.7.0; this host runs \
             zaun:bot/bot@0.1.0 to 1.1.0: it needs a newer zaun-host; using 1.1.0"
        ]
    );
    // Named, it is refused before anything is downloaded.
    let e = resolve::install(&c, &want(Some("2.0.0")), None).unwrap_err();
    assert!(e.contains("it needs a newer zaun-host"), "{e}");
    // An update goes as far as this host runs, and no further.
    let source = Some(c.registries.source(&c.registries.list()[0]));
    let old = hosted(
        APP,
        "1.0.0",
        &reg.publisher,
        json!({}),
        source.clone(),
        None,
    );
    let up = resolve::update(&c, &old).unwrap();
    assert_eq!(up.release.version.as_str(), "1.1.0");
    assert_eq!(up.notes.len(), 1);
    let current = hosted(APP, "1.1.0", &reg.publisher, json!({}), source, None);
    let e = resolve::update(&c, &current).unwrap_err();
    assert!(e.contains("no other release of it runs here"), "{e}");
}
