//! The update check: what it reports, and that it reports only.

use serde_json::json;
use zaun_community_engine::bot_policy::BotPolicy;
use zaun_community_protocol::crypto::SecretKey;

use super::super::BuiltinKeys;
use super::super::check::check;
use super::super::test_kit::{Bot, NOW, Reg, client, hosted, package, release};
use super::tmp;

const APP: &str = "org.acme.ping";

#[test]
fn updates_advisories_yanks_and_revoked_keys_are_reported() {
    let root = tmp("check");
    let reg = Reg::new(&root, "acme");
    let old_key = SecretKey::generate().unwrap();
    let p2 = package(
        APP,
        "1.1.0",
        &reg.publisher,
        json!({"network": ["api.acme.example"]}),
    );
    let p1 = package(APP, "1.0.0", &reg.publisher, json!({}));
    let p0 = package(APP, "0.9.0", &old_key, json!({}));
    let mut r1 = release(APP, &p1);
    r1["yanked"] = json!("loses settings");
    let bot = Bot {
        app_id: APP.into(),
        releases: vec![(release(APP, &p2), p2), (r1, p1), (release(APP, &p0), p0)],
    };
    let rid = zaun_registry::spec::KeyId(zaun_community_protocol::crypto::publisher_id(
        &old_key.public_key(),
    ));
    let extra = json!({
        "advisories": [{"id": "ZBA-2027-0001", "published": "2027-01-10", "severity": "high",
            "summary": "Leaks tokens.", "affected": [{"app_id": APP, "fixed": "1.1.0"}]}],
        "revoked_keys": [{"id": rid.to_string(), "revoked": "2027-01-10"}],
    });
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &extra);
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let source = Some(c.registries.source(&c.registries.list()[0]));
    let bots = [
        hosted(
            APP,
            "1.0.0",
            &reg.publisher,
            json!({}),
            source.clone(),
            None,
        ),
        hosted(
            APP,
            "1.0.0",
            &reg.publisher,
            json!({"network": ["api.acme.example"]}),
            source.clone(),
            None,
        ),
        hosted(APP, "0.9.0", &old_key, json!({}), source, None),
        hosted(
            "org.other.bot",
            "1.0.0",
            &reg.publisher,
            json!({}),
            None,
            None,
        ),
    ];
    // A host that lets bots reach any host: a new one is beyond the grants, not the ceiling.
    let policy = BotPolicy {
        any_network: true,
        ..BotPolicy::default()
    };
    let reports = check(&c, &policy, &bots, true);
    let wider = &reports[0];
    assert_eq!(wider.registry.as_deref(), Some("acme"));
    let update = wider.update.as_ref().unwrap();
    assert_eq!(update.version, "1.1.0");
    assert_eq!(update.beyond_grants, ["network:api.acme.example"]);
    assert!(update.advisories.is_empty());
    assert_eq!(wider.advisories, ["ZBA-2027-0001 (high): Leaks tokens."]);
    assert_eq!(wider.yanked.as_deref(), Some("loses settings"));
    assert!(!wider.revoked_key);
    // Already granted the new host: the update is within its grants.
    assert!(reports[1].update.as_ref().unwrap().beyond_grants.is_empty());
    // The running version's key was revoked.
    assert!(reports[2].revoked_key);
    // A bot from a file has nowhere to look.
    assert!(reports[3].notes[0].contains("did not come from a configured registry"));
    // Without the history (the daily check), no yank is known.
    let daily = check(&c, &policy, &bots[..1], false);
    assert_eq!(daily[0].yanked, None);
    assert_eq!(daily[0].advisories.len(), 1);
}

#[test]
fn an_update_for_a_newer_host_is_a_note_not_an_update() {
    let root = tmp("check-newer-world");
    let reg = Reg::new(&root, "acme");
    let p3 = super::super::test_kit::package_for(
        APP,
        "2.0.0",
        &reg.publisher,
        json!({}),
        "zaun:bot/bot@0.7.0",
    );
    let p2 = package(APP, "1.1.0", &reg.publisher, json!({}));
    let bot = Bot {
        app_id: APP.into(),
        releases: vec![(release(APP, &p3), p3), (release(APP, &p2), p2)],
    };
    reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    let c = client(
        &[&reg],
        BuiltinKeys::default(),
        &root.join("seen.json"),
        NOW,
    );
    let source = Some(c.registries.source(&c.registries.list()[0]));
    let bots = [
        hosted(
            APP,
            "1.0.0",
            &reg.publisher,
            json!({}),
            source.clone(),
            None,
        ),
        hosted(APP, "1.1.0", &reg.publisher, json!({}), source, None),
    ];
    let reports = check(&c, &BotPolicy::default(), &bots, false);
    let needs = "2.0.0 is built for zaun:bot/bot@0.7.0";
    // 1.0.0 may go to 1.1.0, which this host runs; 1.1.0 has nowhere to go here.
    assert_eq!(reports[0].update.as_ref().unwrap().version, "1.1.0");
    assert!(
        reports[0].notes[0].contains(needs),
        "{:?}",
        reports[0].notes
    );
    assert!(reports[1].update.is_none());
    assert!(
        reports[1].notes[0].contains(needs),
        "{:?}",
        reports[1].notes
    );
}
