//! `source` on `bot.install`, `bot.update` and the bot card (specification §8.13): optional,
//! left out when absent, and read by older and newer peers alike.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::bot::{InstallSource, Update};
use zaun_community_protocol::command::object::{BotCard, BotSource, SourceKind};
use zaun_community_protocol::command::{BodyError, Command};
use zaun_community_protocol::ids::AttachmentId;
use zaun_community_protocol::limits::BOT_SOURCE_SIGNATURE_MAX;

const PACKAGE: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";
const CATALOG: &str = "Ab9vQ1uN2mR8sT0pW4yZ6A";
const HISTORY: &str = "Hs9vQ1uN2mR8sT0pW4yZ6A";
const REGISTRY: &str = "3cVW1ikzRWhU2WTpGqTUvT8aPtR_7A5Z0MkwSmSvWGk";

fn parse(name: &str, body: &Value) -> Result<Command, BodyError> {
    Command::parse(name, &body.to_string())
}

fn signature() -> String {
    "A".repeat(4_499)
}

fn source() -> Value {
    json!({"catalog": CATALOG, "signature": signature()})
}

#[test]
fn install_without_source_parses_and_writes_no_key() {
    let body = json!({"package": PACKAGE});
    let Command::BotInstall(install) = parse("bot.install", &body).unwrap() else {
        panic!("not bot.install");
    };
    assert!(install.source.is_none());
    assert_eq!(serde_json::to_value(&install).unwrap(), body);
}

#[test]
fn install_with_source_round_trips() {
    let mut src = source();
    src["history"] = json!(HISTORY);
    let body = json!({"package": PACKAGE, "source": src});
    let Command::BotInstall(install) = parse("bot.install", &body).unwrap() else {
        panic!("not bot.install");
    };
    let got = install.source.as_ref().unwrap();
    assert_eq!(got.catalog.to_string(), CATALOG);
    assert_eq!(got.history.map(|h| h.to_string()).as_deref(), Some(HISTORY));
    assert_eq!(serde_json::to_value(&install).unwrap(), body);
}

#[test]
fn update_with_and_without_source() {
    let bare = json!({"bot_id": PACKAGE, "package": CATALOG});
    let Command::BotUpdate(update) = parse("bot.update", &bare).unwrap() else {
        panic!("not bot.update");
    };
    assert!(update.source.is_none());
    assert_eq!(serde_json::to_value(&update).unwrap(), bare);

    let with = json!({"bot_id": PACKAGE, "package": HISTORY, "source": source()});
    let Command::BotUpdate(update) = parse("bot.update", &with).unwrap() else {
        panic!("not bot.update");
    };
    assert_eq!(serde_json::to_value(&update).unwrap(), with);
    let back: Update = serde_json::from_value(with).unwrap();
    assert_eq!(back, update);
}

#[test]
fn unknown_fields_in_source_are_ignored() {
    let mut src = source();
    src["later"] = json!({"x": 1});
    let body = json!({"package": PACKAGE, "source": src});
    assert!(parse("bot.install", &body).is_ok());
}

#[test]
fn signature_size_is_capped() {
    let at_cap = json!({"package": PACKAGE, "source": {"catalog": CATALOG,
        "signature": format!("{}\n", "A".repeat(BOT_SOURCE_SIGNATURE_MAX - 1))}});
    assert!(parse("bot.install", &at_cap).is_ok());
    let over = json!({"package": PACKAGE, "source": {"catalog": CATALOG,
        "signature": "A".repeat(BOT_SOURCE_SIGNATURE_MAX + 1)}});
    assert!(matches!(
        parse("bot.install", &over),
        Err(BodyError::PayloadTooLarge { ref field, .. }) if field == "source.signature"
    ));
    let blank = json!({"package": PACKAGE, "source": {"catalog": CATALOG, "signature": " \n"}});
    assert!(matches!(
        parse("bot.install", &blank),
        Err(BodyError::BadRequest { field: Some(ref f), .. }) if f == "source.signature"
    ));
}

#[test]
fn source_attachments_are_distinct() {
    let same =
        json!({"package": PACKAGE, "source": {"catalog": PACKAGE, "signature": signature()}});
    assert!(matches!(
        parse("bot.install", &same),
        Err(BodyError::BadRequest { field: Some(ref f), .. }) if f == "source.catalog"
    ));
    for history in [PACKAGE, CATALOG] {
        let body = json!({"bot_id": HISTORY, "package": PACKAGE, "source":
            {"catalog": CATALOG, "signature": signature(), "history": history}});
        assert!(matches!(
            parse("bot.update", &body),
            Err(BodyError::BadRequest { field: Some(ref f), .. }) if f == "source.history"
        ));
    }
    let missing = json!({"package": PACKAGE, "source": {"signature": signature()}});
    assert!(parse("bot.install", &missing).is_err());
}

fn card() -> Value {
    json!({
        "bot_id": PACKAGE, "member_id": CATALOG, "app_id": "org.example.ping", "name": "Ping",
        "version": "1.0.0", "publisher": REGISTRY, "signed": true, "kind": "hosted",
        "state": "enabled", "permissions": "0", "capabilities": {}, "events": [],
        "installed_at": 1, "installed_by": null, "updated_at": 1, "granted_at": 1
    })
}

#[test]
fn old_card_without_source_reads_and_writes_unchanged() {
    let parsed: BotCard = serde_json::from_value(card()).unwrap();
    assert!(parsed.source.is_none());
    let out = serde_json::to_value(&parsed).unwrap();
    assert!(out.get("source").is_none());
}

#[test]
fn card_source_round_trips() {
    for (kind, k) in [
        ("official", SourceKind::Official),
        ("community", SourceKind::Community),
        ("third_party", SourceKind::ThirdParty),
    ] {
        let mut v = card();
        v["source"] = json!({"kind": kind, "registry_id": REGISTRY, "registry_name": "acme"});
        let parsed: BotCard = serde_json::from_value(v.clone()).unwrap();
        let source = parsed.source.as_ref().unwrap();
        assert_eq!(source.kind, k);
        assert!(source.from_registry());
        let back = serde_json::to_value(&parsed).unwrap();
        assert_eq!(back["source"], v["source"]);
    }
    let direct = serde_json::to_value(BotSource::direct()).unwrap();
    assert_eq!(direct, json!({"kind": "direct"}));
    assert!(!BotSource::direct().from_registry());
}

#[test]
fn unknown_source_kind_reads_as_direct() {
    let mut v = card();
    v["source"] = json!({"kind": "someday", "registry_id": REGISTRY, "extra": 1});
    let parsed: BotCard = serde_json::from_value(v).unwrap();
    let source = parsed.source.unwrap();
    assert_eq!(source.kind, SourceKind::Direct);
    assert!(!source.from_registry());
}

#[test]
fn install_source_is_constructible() {
    let s = InstallSource {
        catalog: AttachmentId::from_b64(CATALOG).unwrap(),
        signature: signature(),
        history: None,
    };
    assert!(s.check(AttachmentId::from_b64(PACKAGE).unwrap()).is_ok());
    assert!(s.check(AttachmentId::from_b64(CATALOG).unwrap()).is_err());
}
