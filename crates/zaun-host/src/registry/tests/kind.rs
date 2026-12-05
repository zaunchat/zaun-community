//! Marks come only from built-in keys, never from a name or a catalog field.

use zaun_community_protocol::command::object::SourceKind;
use zaun_registry::spec::RegistryKey;

use super::super::test_kit::{Reg, config};
use super::super::{BuiltinKeys, Registries};
use super::tmp;

#[test]
fn official_and_community_come_only_from_the_built_in_keys() {
    let root = tmp("kind");
    let (off, com, acme) = (
        Reg::new(&root, "o"),
        Reg::new(&root, "c"),
        Reg::new(&root, "acme"),
    );
    let builtin = BuiltinKeys {
        official: Some(off.key.clone()),
        community: Some(com.key.clone()),
    };
    // The built-in registries in use, plus a configured one.
    let mut cfg = config(&[&acme]);
    cfg.default_registries = true;
    let regs = Registries::new(&cfg, builtin.clone());
    assert_eq!(regs.kind(&off.key.id()), SourceKind::Official);
    assert_eq!(regs.kind(&com.key.id()), SourceKind::Community);
    // The configured registry's catalog says `profile = "official"`: it is still third party.
    assert_eq!(regs.kind(&acme.key.id()), SourceKind::ThirdParty);
    let other: RegistryKey = Reg::new(&root, "x").key;
    assert_eq!(regs.kind(&other.id()), SourceKind::Direct);
    let names: Vec<&str> = regs.list().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["official", "community", "acme"]);
    // A configured entry with the official key, when the built-ins are off, is still Official:
    // the key decides, not the name.
    let mirror = Registries::new(&config(&[&off]), builtin);
    assert_eq!(mirror.kind(&off.key.id()), SourceKind::Official);
    assert_eq!(
        mirror.source(&mirror.list()[0]).registry_name.as_deref(),
        Some("o")
    );
}

#[cfg(not(feature = "test-registry-keys"))]
#[test]
fn the_compiled_keys_make_both_built_in_registries_usable() {
    let (compiled, warning) = BuiltinKeys::compiled().unwrap();
    assert_eq!(warning, None);
    let (official, community) = (
        compiled.official_id().unwrap(),
        compiled.community_id().unwrap(),
    );
    let regs = Registries::new(&crate::config::BotsConfig::default(), compiled);
    let names: Vec<&str> = regs.list().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["official", "community"]);
    assert!(regs.notes().is_empty());
    assert_eq!(regs.kind(&official), SourceKind::Official);
    assert_eq!(regs.kind(&community), SourceKind::Community);
}

#[test]
fn built_in_registries_without_a_real_key_are_skipped_with_a_note() {
    let regs = Registries::new(
        &crate::config::BotsConfig::default(),
        BuiltinKeys::default(),
    );
    assert!(regs.list().is_empty());
    assert_eq!(
        regs.notes(),
        [
            "registry \"official\" skipped: no registry key is built into this release",
            "registry \"community\" skipped: no registry key is built into this release",
        ]
    );
    assert!(
        regs.by_name("official")
            .unwrap_err()
            .contains("no registry key")
    );
    assert!(regs.by_name("nope").unwrap_err().contains("registry list"));
    let off = Registries::new(
        &crate::config::BotsConfig {
            default_registries: false,
            ..crate::config::BotsConfig::default()
        },
        BuiltinKeys::default(),
    );
    assert!(off.notes().is_empty());
}

#[cfg(feature = "test-registry-keys")]
#[test]
fn the_test_feature_reads_registry_pub_files_only() {
    use zaun_registry::keys::{KeyKind, SecretKeyFile};
    let dir = tmp("kind-test-keys");
    let (_, official) = SecretKeyFile::generate(KeyKind::Registry).unwrap();
    let (_, publisher) = SecretKeyFile::generate(KeyKind::Publisher).unwrap();
    official.write(&dir.join("official.pub")).unwrap();
    publisher.write(&dir.join("publisher.pub")).unwrap();
    let o = dir.join("official.pub").display().to_string();
    let keys = super::super::builtin::test_keys(&format!("{o},")).unwrap();
    assert_eq!(keys.official_id(), Some(official.id));
    assert_eq!(keys.community, None);
    let p = dir.join("publisher.pub").display().to_string();
    assert!(super::super::builtin::test_keys(&format!(",{p}")).is_err());
    assert!(super::super::builtin::test_keys("/nope.pub").is_err());
}
