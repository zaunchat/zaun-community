//! `zaun-host dev` pieces that need no bot: the folder rules, dev versions, repacking, the
//! world a component imports, and slash-command arguments.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use zaun_community_protocol::command::object::{CommandOption, OptionType, OptionValueKind};
use zaun_community_protocol::signed::{parse_package, verify_package};

use super::{DataDir, DevBot, MARKER, dev_version, options, words, world_of};

#[test]
fn a_real_or_foreign_folder_is_refused_and_a_dev_one_is_emptied() {
    let root = tempfile::tempdir().unwrap();
    // New and empty folders are fine.
    let new = root.path().join("new");
    assert!(matches!(
        DataDir::open(Some(&new)).unwrap(),
        DataDir::Kept(_)
    ));
    assert!(new.join(MARKER).is_file());
    // A folder with anything else in it is never touched.
    let other = root.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("notes.txt"), "keep").unwrap();
    let e = DataDir::open(Some(&other)).unwrap_err().to_string();
    assert!(e.contains("not a dev folder"), "{e}");
    assert!(other.join("notes.txt").exists());
    // A real host's data directory is refused even when someone marked it.
    let real = root.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("host.key"), "k").unwrap();
    std::fs::write(real.join(MARKER), "").unwrap();
    let e = DataDir::open(Some(&real)).unwrap_err().to_string();
    assert!(e.contains("real host"), "{e}");
    assert!(real.join("host.key").exists());
    // An earlier dev run's folder starts afresh.
    std::fs::write(new.join("host.db"), "old").unwrap();
    DataDir::open(Some(&new)).unwrap();
    assert!(!new.join("host.db").exists());
    // The default is a temporary folder, gone when the session ends.
    let temp = DataDir::open(None).unwrap();
    let path = temp.path().to_owned();
    assert!(path.join(MARKER).is_file());
    drop(temp);
    assert!(!path.exists());
}

#[test]
fn every_load_gets_a_higher_version() {
    assert_eq!(dev_version("1.2.3", None, 1), "1.2.3-dev.1");
    assert_eq!(
        dev_version("1.2.3-beta.4", Some("1.2.3-dev.1"), 2),
        "1.2.3-dev.2"
    );
    // The manifest went down: the running core stays, so the update still rises.
    assert_eq!(dev_version("0.9.0", Some("1.2.3-dev.2"), 3), "1.2.3-dev.3");
    assert_eq!(dev_version("2.0.0", Some("1.2.3-dev.3"), 4), "2.0.0-dev.4");
    assert_eq!(dev_version("junk", None, 5), "0.0.0-dev.5");
    // Numeric pre-release identifiers compare as numbers.
    assert_eq!(
        dev_version("1.0.0", Some("1.0.0-dev.9"), 10),
        "1.0.0-dev.10"
    );
}

#[test]
fn a_bare_component_is_repacked_with_a_made_up_manifest_and_its_world() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("My_Bot.wasm");
    let mut wasm = b"\0asm\x0d\0\x01\0".to_vec();
    wasm.extend_from_slice(b"..zaun:bot/messages@0.2.0..zaun:bot/log@0.2.0..");
    std::fs::write(&path, &wasm).unwrap();
    let bot = DevBot::load(&path).unwrap();
    assert_eq!(bot.app_id(), "dev.local.my-bot");
    assert_eq!(bot.world, "zaun:bot/bot@0.2.0");
    let file = bot.package("0.0.0-dev.1", 1).unwrap();
    let p = verify_package(parse_package(&file).unwrap(), true).unwrap();
    assert!(!p.signed());
    assert_eq!(p.header.version, "0.0.0-dev.1");
    assert_eq!(p.component, wasm);
    let manifest: serde_json::Value = serde_json::from_slice(&p.manifest).unwrap();
    assert_eq!(manifest["version"], "0.0.0-dev.1");
    assert_eq!(manifest["capabilities"]["storage_bytes"], 16 << 20);

    // A package's manifest and world are kept; only the version changes.
    let zbot = dir.path().join("b.zbot");
    std::fs::write(&zbot, &file).unwrap();
    let again = DevBot::load(&zbot).unwrap();
    assert_eq!(again.world, "zaun:bot/bot@0.2.0");
    let p = parse_package(&again.package("0.0.0-dev.2", 2).unwrap()).unwrap();
    assert_eq!(p.header.version, "0.0.0-dev.2");
    assert_eq!(p.header.app_id, "dev.local.my-bot");

    std::fs::write(&path, b"not a bot").unwrap();
    assert!(DevBot::load(&path).is_err());
}

#[test]
fn a_component_without_zaun_imports_gets_the_newest_world() {
    let newest = zaun_community_protocol::signed::SUPPORTED_WORLDS
        .last()
        .unwrap();
    assert_eq!(world_of(b"\0asm"), *newest);
    assert_eq!(world_of(b"zaun:bot/x@9.9.9"), *newest);
}

fn opt(kind: u8, name: &str, required: bool) -> CommandOption {
    serde_json::from_value(json!({"type": kind, "name": name, "description": "d",
        "required": required}))
    .unwrap()
}

#[test]
fn slash_arguments_fill_the_options_by_name_then_in_order() {
    assert_eq!(words(r#"a "b c" 'd' "#), ["a", "b c", "d"]);
    let defs = [
        opt(4, "sides", true),
        opt(5, "loud", false),
        opt(3, "note", false),
    ];
    let none = |_: OptionType, _: &str| None;
    let args = words("loud:yes 20 good luck all");
    let got = options(&defs, &args, &none).unwrap();
    assert_eq!(got.len(), 3);
    assert_eq!(got[0].value, Some(OptionValueKind::Number(20.0)));
    assert_eq!(got[1].value, Some(OptionValueKind::Bool(true)));
    assert_eq!(
        got[2].value,
        Some(OptionValueKind::String("good luck all".into()))
    );
    let e = options(&defs, &words("loud:yes"), &none).unwrap_err();
    assert!(e.contains("sides"), "{e}");
    let e = options(&defs, &words("many"), &none).unwrap_err();
    assert!(e.contains("integer"), "{e}");
    // Members and channels by name.
    let defs = [opt(6, "who", true)];
    let ids =
        |k: OptionType, w: &str| (k == OptionType::User && w == "@tester").then(|| "T".into());
    let got = options(&defs, &words("@tester"), &ids).unwrap();
    assert_eq!(got[0].value, Some(OptionValueKind::String("T".into())));
    // A subcommand is chosen by its name.
    let mut sub = opt(1, "add", false);
    sub.options = vec![opt(3, "item", true)];
    let defs = [sub, opt(1, "list", false)];
    let got = options(&defs, &words("add milk"), &none).unwrap();
    assert_eq!(got[0].name, "add");
    assert_eq!(
        got[0].options[0].value,
        Some(OptionValueKind::String("milk".into()))
    );
    assert!(options(&defs, &words("milk"), &none).is_err());
}
