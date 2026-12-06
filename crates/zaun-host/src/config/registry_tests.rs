use std::path::Path;

use super::*;

fn with(section: &str) -> Result<FileConfig, ConfigError> {
    FileConfig::parse(&format!("data_dir = \"/d\"\n[bots]\n{section}"))
}

/// A registry public key, base64url, from a key generated here.
fn key() -> String {
    let (_, public) =
        zaun_registry::keys::SecretKeyFile::generate(zaun_registry::keys::KeyKind::Registry)
            .unwrap();
    zaun_community_protocol::b64::encode(public.key.as_bytes())
}

fn entry(name: &str, key: &str) -> String {
    format!(
        "[[bots.registry]]\nname = \"{name}\"\nurl = \"https://bots.acme.example/catalog.json\"\nkey = \"{key}\"\n"
    )
}

#[test]
fn registry_settings_default_to_todays_behaviour() {
    let c = FileConfig::parse("data_dir = \"/d\"\n").unwrap().bots;
    assert_eq!(c.install_policy, InstallPolicyName::Any);
    assert_eq!(c.auto_update, AutoUpdate::Off);
    assert!(c.default_registries && c.registries.is_empty() && c.trusted_publishers.is_empty());
    assert!(!c.allow_update_checks);
}

#[test]
fn every_registry_key_parses() {
    let k = key();
    let text = format!(
        "install_policy = \"registries\"\nallow_update_checks = true\nauto_update = \"within-grants\"\n\
         default_registries = false\n{}mirror_dir = \"/srv/acme\"\nprivate = true\n",
        entry("acme-2", &k)
    );
    let c = with(&text).unwrap().bots;
    assert_eq!(c.install_policy, InstallPolicyName::Registries);
    assert_eq!(c.auto_update, AutoUpdate::WithinGrants);
    assert!(!c.default_registries);
    let r = &c.registries[0];
    assert_eq!(r.name, "acme-2");
    assert_eq!(r.url.as_str(), "https://bots.acme.example/catalog.json");
    assert!(r.private && r.mirror_dir.as_deref() == Some(Path::new("/srv/acme")));
    let p = zaun_community_protocol::b64::encode(r.key.id().0.as_bytes());
    let pubs = with(&format!(
        "install_policy = \"publishers\"\ntrusted_publishers = [\"{p}\"]\n"
    ))
    .unwrap()
    .bots;
    assert_eq!(pubs.trusted_publishers, vec![r.key.id().0]);
}

#[test]
fn bad_registry_settings_are_refused_without_echoing_values() {
    let k = key();
    let bad = [
        entry("Acme", &k),
        entry("official", &k),
        entry("community", &k),
        entry("acme", "not-a-key"),
        entry("acme", &k).replace("https://", "http://"),
        format!("{}{}", entry("acme", &k), entry("acme", &key())),
        format!("{}{}", entry("acme", &k), entry("beta", &k)),
        format!("{}mirror_dir = \"relative/dir\"\n", entry("acme", &k)),
        format!("{}secret = \"x\"\n", entry("acme", &k)),
    ];
    for text in bad {
        let e = with(&text).unwrap_err();
        assert!(!e.to_string().contains(&k), "{e}");
    }
    assert!(matches!(
        with("auto_update = \"within-grants\"\n").unwrap_err(),
        ConfigError::Needs(_)
    ));
    assert!(matches!(
        with("install_policy = \"publishers\"\n").unwrap_err(),
        ConfigError::Needs(_)
    ));
    assert!(matches!(
        with("trusted_publishers = [\"nope\"]\n").unwrap_err(),
        ConfigError::BadPublisher(0)
    ));
    assert!(with("install_policy = \"everyone\"\n").is_err());
    assert!(with("auto_update = \"on\"\n").is_err());
}
