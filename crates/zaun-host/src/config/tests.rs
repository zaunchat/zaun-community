use std::path::{Path, PathBuf};

use zaun_community_engine::{AttachmentLimits, CreationPolicy};
use zaun_community_protocol::limits::IN_FLIGHT_DEFAULT;

use super::*;
use crate::log::Level;

const SMP: &str = "smp://hpq7_4gGJiilmz5Rf-CswuU5kZGkm_zOIooSw6yALRg=@127.0.0.1:5223";
const XFTP: &str = "xftp://hpq7_4gGJiilmz5Rf-CswuU5kZGkm_zOIooSw6yALRg=@127.0.0.1:5443";

fn minimal() -> String {
    format!("data_dir = \"/var/lib/zaun-host\"\nsmp_servers = [\"{SMP}\"]\n")
}

#[test]
fn a_minimal_file_takes_the_defaults() {
    let c = FileConfig::parse(&minimal()).unwrap();
    assert_eq!(c.data_dir, PathBuf::from("/var/lib/zaun-host"));
    assert_eq!(c.smp_servers, vec![SMP.to_owned()]);
    assert!(c.xftp_servers.is_empty());
    assert_eq!(c.max_connections, DEFAULT_MAX_CONNECTIONS);
    assert_eq!(c.in_flight_window, IN_FLIGHT_DEFAULT);
    assert_eq!(c.creation, CreationPolicy::Closed);
    assert_eq!(c.log_level, Level::Info);
    assert_eq!(
        c.passphrase_file,
        PathBuf::from("/var/lib/zaun-host/simplex.key")
    );
}

#[test]
fn key_files_default_to_the_data_dir_and_can_live_elsewhere() {
    let c = FileConfig::parse(&minimal()).unwrap();
    assert_eq!(
        c.host_key_file,
        PathBuf::from("/var/lib/zaun-host/host.key")
    );
    assert_eq!(
        c.secret_key_file,
        PathBuf::from("/var/lib/zaun-host/secret.key")
    );
    let text = format!(
        "{}[keys]\nhost_key_file = \"/keys/h.key\"\nsecret_key_file = \"/keys/s.key\"\n",
        minimal()
    );
    let c = FileConfig::parse(&text).unwrap();
    assert_eq!(c.host_key_file, PathBuf::from("/keys/h.key"));
    assert_eq!(c.secret_key_file, PathBuf::from("/keys/s.key"));
    assert!(c.passphrase_flag.is_none(), "never from the file");
    let bad = format!("{}[keys]\nkey = \"x\"\n", minimal());
    assert!(FileConfig::parse(&bad).is_err());
}

#[test]
fn every_key_parses() {
    let id = "A".repeat(43);
    let text = format!(
        "{}xftp_servers = [\"{XFTP}\"]\nmax_connections = 50\nin_flight_window = 32\n\
         community_creation = \"allow_list\"\ncreation_allow_list = [\"{id}\"]\n\
         log_level = \"debug\"\npassphrase_file = \"/run/secrets/zaun\"\n",
        minimal()
    );
    let c = FileConfig::parse(&text).unwrap();
    assert_eq!(c.xftp_servers, vec![XFTP.to_owned()]);
    assert_eq!(c.max_connections, 50);
    assert_eq!(c.in_flight_window, 32);
    assert!(matches!(c.creation, CreationPolicy::AllowList(ref ids) if ids.len() == 1));
    assert_eq!(c.log_level, Level::Debug);
    assert_eq!(c.passphrase_file, PathBuf::from("/run/secrets/zaun"));
    let open = format!("{}community_creation = \"open\"\n", minimal());
    assert_eq!(
        FileConfig::parse(&open).unwrap().creation,
        CreationPolicy::Open
    );
}

#[test]
fn no_smp_servers_means_the_official_presets() {
    // Missing or empty, the list stays empty: `simplex-client` then uses its presets.
    for text in [
        "data_dir = \"/d\"\n",
        "data_dir = \"/d\"\nsmp_servers = []\n",
    ] {
        let c = FileConfig::parse(text).unwrap();
        assert!(c.smp_servers.is_empty(), "{text}");
    }
}

#[test]
fn secrets_are_refused_and_never_echoed() {
    for key in ["passphrase", "key", "host_key", "store_key", "password"] {
        let text = format!("{}{key} = \"hunter2-secret\"\n", minimal());
        let err = FileConfig::parse(&text).unwrap_err();
        assert!(matches!(err, ConfigError::Syntax { line: 3, .. }), "{key}");
        assert!(!err.to_string().contains("hunter2"), "{err}");
    }
    let with_password = SMP.replace("=@", "=:hunter2-secret@");
    let text = format!("data_dir = \"/d\"\nsmp_servers = [\"{with_password}\"]\n");
    let err = FileConfig::parse(&text).unwrap_err();
    assert!(matches!(err, ConfigError::ServerPassword { index: 0, .. }));
    assert!(!err.to_string().contains("hunter2"));
    let xftp_password = XFTP.replace("=@", "=:hunter2-secret@");
    let text = format!("{}xftp_servers = [\"{xftp_password}\"]\n", minimal());
    assert!(matches!(
        FileConfig::parse(&text),
        Err(ConfigError::ServerPassword { .. })
    ));
}

#[test]
fn bad_values_are_refused() {
    let cases = [
        "smp_servers = [\"xftp://x@h\"]".to_owned(),
        "smp_servers = [\"smp://not-base64@h\"]".to_owned(),
        format!("smp_servers = [\"{SMP}\"]\nmax_connections = 0"),
        format!("smp_servers = [\"{SMP}\"]\nin_flight_window = 65"),
        format!("smp_servers = [\"{SMP}\"]\nin_flight_window = 31"),
        format!("smp_servers = [\"{SMP}\"]\ncommunity_creation = \"allow_list\""),
        format!(
            "smp_servers = [\"{SMP}\"]\ncreation_allow_list = [\"{}\"]",
            "A".repeat(43)
        ),
        format!(
            "smp_servers = [\"{SMP}\"]\ncommunity_creation = \"allow_list\"\n\
             creation_allow_list = [\"short\"]"
        ),
        format!("smp_servers = [\"{SMP}\"]\ncommunity_creation = \"sometimes\""),
        format!("smp_servers = [\"{SMP}\"]\nlog_level = \"loud\""),
        format!("smp_servers = [\"{SMP}\"]\nxftp_servers = [\"{SMP}\"]"),
    ];
    for case in cases {
        let text = format!("data_dir = \"/d\"\n{case}\n");
        assert!(FileConfig::parse(&text).is_err(), "{case}");
    }
}

#[test]
fn a_rendered_file_parses_back_and_holds_no_secret() {
    let text = render(
        Path::new("/srv/zaun \"host\""),
        &[SMP.to_owned()],
        &[XFTP.to_owned()],
    );
    let c = FileConfig::parse(&text).unwrap();
    assert_eq!(c.data_dir, PathBuf::from("/srv/zaun \"host\""));
    assert_eq!(c.smp_servers, vec![SMP.to_owned()]);
    assert_eq!(c.xftp_servers, vec![XFTP.to_owned()]);
    let defaults = FileConfig::parse(&render(Path::new("/d"), &[], &[])).unwrap();
    assert!(defaults.smp_servers.is_empty());
}

#[test]
fn the_shipped_example_config_parses() {
    let text = include_str!("../../../../deploy/zaun-host.example.toml");
    let c = FileConfig::parse(text).unwrap();
    assert_eq!(c.data_dir, PathBuf::from("/var/lib/zaun-host"));
    assert!(
        c.smp_servers.is_empty(),
        "the example uses the official servers"
    );
    for word in ["passphrase =", "key =", "password"] {
        assert!(!text.contains(word), "{word}");
    }
    let a = c.attachments.unwrap();
    assert_eq!((a.max_bytes, a.transfers), (25 * 1024 * 1024, 8));
    assert!(
        text.contains("[expressions]"),
        "the example shows every section"
    );
    assert!(c.expressions.is_some());
}

#[test]
fn attachments_default_on_can_be_turned_off_and_are_bounded() {
    let base = "data_dir = \"/d\"\n";
    let on = FileConfig::parse(base).unwrap();
    assert_eq!(on.attachments, Some(AttachmentLimits::default()));
    let off = FileConfig::parse(&format!("{base}[attachments]\nenabled = false\n")).unwrap();
    assert_eq!(off.attachments, None);
    for bad in [
        "max_file_mb = 0",
        "max_file_mb = 2048",
        "transfers = 13",
        "community_quota_mb = 0",
        "secret = 1",
    ] {
        let text = format!("{base}[attachments]\n{bad}\n");
        assert!(FileConfig::parse(&text).is_err(), "{bad}");
    }
}

#[test]
fn voice_defaults_on_and_checks_its_servers_and_policy() {
    use zaun_community_protocol::command::object::IcePolicy;
    let base = "data_dir = \"/d\"\n";
    let on = FileConfig::parse(base).unwrap().voice.unwrap();
    assert_eq!(on.mesh_max, 8);
    assert!(on.ice_servers.is_empty());
    let off = FileConfig::parse(&format!("{base}[voice]\nenabled = false\n")).unwrap();
    assert_eq!(off.voice, None);
    let text = format!(
        "{base}[voice]\nmesh_max = 4\nice_servers = [\"stun:stun.example.net:3478\", \
         \"turns:turn.example.net:5349?transport=tcp\"]\nice_policy = \"all\"\n\
         ice_credentials_file = \"/run/secrets/turn.toml\"\n"
    );
    let v = FileConfig::parse(&text).unwrap().voice.unwrap();
    assert_eq!(v.mesh_max, 4);
    assert_eq!(v.ice_servers.len(), 2);
    assert_eq!(v.ice_policy, IcePolicy::All);
    assert_eq!(
        v.ice_credentials_file,
        Some(PathBuf::from("/run/secrets/turn.toml"))
    );
    for bad in [
        "mesh_max = 1",
        "mesh_max = 11",
        "ice_servers = [\"http://turn.example.net\"]",
        "ice_servers = [\"turn://turn.example.net\"]",
        "ice_servers = [\"turn:\"]",
        "ice_servers = [\"turn:turn example\"]",
        "ice_policy = \"relay\"",
        "ice_policy = \"direct\"",
        "credential = \"x\"",
    ] {
        let text = format!("{base}[voice]\n{bad}\n");
        assert!(FileConfig::parse(&text).is_err(), "{bad}");
    }
    // Cloudflare's TURN URLs: RFC 7065 transports in a query string.
    let text = format!(
        "{base}[voice]\nice_servers = [\"stun:stun.cloudflare.com:3478\", \
         \"turn:turn.cloudflare.com:3478?transport=udp\", \
         \"turn:turn.cloudflare.com:3478?transport=tcp\", \
         \"turns:turn.cloudflare.com:5349?transport=tcp\", \
         \"turns:turn.cloudflare.com:443?transport=tcp\"]\n"
    );
    let v = FileConfig::parse(&text).unwrap().voice.unwrap();
    assert_eq!(v.ice_servers.len(), 5);
    assert_eq!(v.ice_policy, IcePolicy::Relay);
    assert_eq!(
        v.ice_servers[1],
        "turn:turn.cloudflare.com:3478?transport=udp"
    );
    // A URL with a username never reaches the config, and the error does not repeat it.
    let text = format!("{base}[voice]\nice_servers = [\"turn:alice:hunter2@turn.example.net\"]\n");
    let e = FileConfig::parse(&text).unwrap_err().to_string();
    assert!(
        e.contains("ice_credentials_file") && !e.contains("hunter2"),
        "{e}"
    );
}

#[test]
fn voice_takes_a_turn_secret_or_a_credentials_file_never_both() {
    let base = "data_dir = \"/d\"\n[voice]\nice_servers = [\"turn:turn.example.net:3478\"]\n";
    let v = FileConfig::parse(base).unwrap().voice.unwrap();
    assert_eq!(v.turn_secret_file, None);
    assert_eq!(v.turn_credential_ttl_s, 21_600, "6 h by default");
    let text = format!(
        "{base}turn_secret_file = \"/run/secrets/turn-secret\"\nturn_credential_ttl_s = 3600\n"
    );
    let v = FileConfig::parse(&text).unwrap().voice.unwrap();
    assert_eq!(
        v.turn_secret_file,
        Some(PathBuf::from("/run/secrets/turn-secret"))
    );
    assert_eq!(v.turn_credential_ttl_s, 3_600);
    let both = format!("{base}turn_secret_file = \"/s\"\nice_credentials_file = \"/c\"\n");
    let e = FileConfig::parse(&both).unwrap_err().to_string();
    assert!(e.contains("turn_secret_file"), "{e}");
    for ttl in [0, 59, 604_801] {
        let text = format!("{base}turn_credential_ttl_s = {ttl}\n");
        assert!(FileConfig::parse(&text).is_err(), "{ttl}");
    }
}
