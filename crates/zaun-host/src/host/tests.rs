use simplex_client::xftp::{XftpServer, preset_servers};
use zaun_community_protocol::crypto::SecretKey;

use super::HostConfig;
use super::engine::voice_config;
use crate::config::VoiceFile;
use crate::error::HostError;
use crate::keys::passphrase::Passphrase;

fn config(smp: Vec<String>) -> HostConfig {
    let key = SecretKey::generate().unwrap();
    let passphrase = Passphrase::new("host-config-test-only".to_owned().into()).unwrap();
    HostConfig::new("/srv/zaun", key, passphrase, smp)
}

#[test]
fn no_smp_server_hands_simplex_client_no_smp_relay_so_it_uses_its_presets() {
    // `simplex-client` uses its preset SMP servers exactly when no relay starts with
    // `smp://` (`ClientBuilder::relay`); an XFTP relay does not count as one.
    let mut c = config(Vec::new());
    c.xftp_servers =
        vec!["xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org".to_owned()];
    c.validate().unwrap();
    assert!(c.relays().iter().all(|r| !r.starts_with("smp://")));
}

#[test]
fn named_smp_servers_are_the_only_smp_relays() {
    let smp = "smp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@smp.example.org";
    let c = config(vec![smp.to_owned()]);
    c.validate().unwrap();
    assert_eq!(c.relays(), vec![smp.to_owned()]);
}

#[test]
fn attachments_need_file_servers() {
    // The official SMP servers come with the official file servers.
    assert!(config(Vec::new()).engine_config().attachments.is_some());
    // Own SMP servers and no XFTP server: no file transfer, so no attachments.
    let smp = "smp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@smp.example.org";
    let mut own = config(vec![smp.to_owned()]);
    assert!(own.engine_config().attachments.is_none());
    own.xftp_servers =
        vec!["xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org".to_owned()];
    assert!(own.engine_config().attachments.is_some());
    own.attachments = None;
    assert!(own.engine_config().attachments.is_none());
}

#[test]
fn members_are_told_the_exact_file_servers_the_client_downloads_from() {
    // The official servers: all twelve presets, as their addresses parse back.
    let presets = config(Vec::new()).engine_config().file_servers;
    assert_eq!(presets.len(), preset_servers().len());
    let parsed: Vec<XftpServer> = presets.iter().map(|s| s.parse().unwrap()).collect();
    assert_eq!(parsed, preset_servers());
    // Named XFTP servers replace the presets, with or without named SMP servers.
    let xftp = "xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org:5443";
    let mut c = config(Vec::new());
    c.xftp_servers = vec![xftp.to_owned()];
    assert_eq!(c.engine_config().file_servers, vec![xftp.to_owned()]);
    let smp = "smp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@smp.example.org";
    c.smp_servers = vec![smp.to_owned()];
    assert_eq!(c.engine_config().file_servers, vec![xftp.to_owned()]);
    // No file transfer, or attachments off: nothing is advertised.
    c.xftp_servers.clear();
    assert!(c.engine_config().file_servers.is_empty());
    let mut off = config(Vec::new());
    off.attachments = None;
    assert!(off.engine_config().file_servers.is_empty());
}

#[test]
fn voice_hands_turn_servers_their_credentials_from_a_private_file() {
    use std::os::unix::fs::PermissionsExt;
    use zaun_community_protocol::command::object::IcePolicy;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("turn.toml");
    crate::keys::private_file::create(&path, b"username = \"zaun\"\ncredential = \"s3cret\"\n")
        .unwrap();
    let file = VoiceFile {
        mesh_max: 6,
        ice_servers: vec![
            "stun:stun.example.net:3478".to_owned(),
            "turn:turn.example.net:3478".to_owned(),
        ],
        ice_policy: IcePolicy::Relay,
        ice_credentials_file: Some(path.clone()),
        turn_secret_file: None,
        turn_credential_ttl_s: crate::config::TURN_CREDENTIAL_TTL_S,
    };
    let v = voice_config(&file).unwrap();
    assert_eq!(v.mesh_max, 6);
    assert_eq!(v.ice_servers[0].username, None, "STUN gets no credentials");
    assert_eq!(v.ice_servers[1].username.as_deref(), Some("zaun"));
    assert_eq!(v.ice_servers[1].credential.as_deref(), Some("s3cret"));
    assert_eq!(v.policy(), IcePolicy::Relay);
    assert!(!format!("{v:?}").contains("s3cret"), "Debug redacts");
    let mut c = config(Vec::new());
    c.voice = Some(v);
    assert_eq!(c.engine_config().voice.unwrap().mesh_max, 6);

    // Readable by others: refused. Malformed: refused without echoing it.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(
        voice_config(&file),
        Err(HostError::IceCredentials(_))
    ));
    let bad = dir.path().join("bad.toml");
    crate::keys::private_file::create(&bad, b"password = \"s3cret\"\n").unwrap();
    let file = VoiceFile {
        ice_credentials_file: Some(bad),
        ..file
    };
    let e = voice_config(&file).unwrap_err().to_string();
    assert!(!e.contains("s3cret"), "{e}");
}
