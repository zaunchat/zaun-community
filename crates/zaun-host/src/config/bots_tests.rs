use super::*;

fn with(section: &str) -> Result<FileConfig, ConfigError> {
    FileConfig::parse(&format!("data_dir = \"/d\"\n[bots]\n{section}"))
}

#[test]
fn bots_default_to_the_safe_ceiling() {
    let c = FileConfig::parse("data_dir = \"/d\"\n").unwrap();
    assert_eq!(c.bots, BotsConfig::default());
    assert!(c.bots.enabled);
    assert!(
        !c.bots.allow_remote_install,
        "only the operator installs unless it opts in"
    );
    assert!(!c.bots.allow_network && !c.bots.allow_unsigned && !c.bots.allow_update_checks);
    assert_eq!((c.bots.max_bots, c.bots.max_memory_mb), (20, 64));
    assert_eq!((c.bots.cpu_ms_per_call, c.bots.max_storage_mb), (500, 64));
    assert_eq!(
        (c.bots.http_timeout_secs, c.bots.media_open_timeout_secs),
        (10, 10)
    );
    assert_eq!(
        (
            c.bots.http_requests_per_minute,
            c.bots.storage_writes_per_minute
        ),
        (120, 600)
    );
}

#[test]
fn every_bots_key_parses() {
    let c = with(
        "enabled = false\nallow_remote_install = true\nallow_unsigned = true\nmax_bots = 50\n\
         allow_network = true\nnetwork_allow_list = [\"api.example.org\", \"*.example.net\"]\n\
         max_memory_mb = 128\ncpu_ms_per_call = 1000\nmax_storage_mb = 16\n\
         allow_update_checks = true\nvoice_direct = true\n\
         local_network_allow_list = [\"127.0.0.1:8787\", \"[::1]:80\"]\nhttp_proxy = \"socks5h://127.0.0.1:9050\"\n\
         http_timeout_secs = 120\nmedia_open_timeout_secs = 60\n\
         http_requests_per_minute = 30\nstorage_writes_per_minute = 6000\n",
    )
    .unwrap()
    .bots;
    assert!(!c.enabled && c.allow_remote_install && c.allow_unsigned && c.allow_network);
    assert_eq!(c.network_allow_list.len(), 2);
    assert_eq!(c.max_bots, 50);
    assert!(c.voice_direct);
    assert_eq!(c.local_network_allow_list, ["127.0.0.1:8787", "[::1]:80"]);
    assert!(with("local_network_allow_list = [\"http://127.0.0.1:8787\"]\n").is_err());
    assert_eq!(c.http_proxy.as_deref(), Some("socks5h://127.0.0.1:9050"));
    assert_eq!((c.http_timeout_secs, c.media_open_timeout_secs), (120, 60));
    assert_eq!(
        (c.http_requests_per_minute, c.storage_writes_per_minute),
        (30, 6_000)
    );
}

#[test]
fn bots_ranges_are_checked_by_key() {
    for (text, key) in [
        ("max_bots = 51\n", "bots.max_bots"),
        ("max_bots = 0\n", "bots.max_bots"),
        ("max_memory_mb = 1\n", "bots.max_memory_mb"),
        ("cpu_ms_per_call = 0\n", "bots.cpu_ms_per_call"),
        ("max_storage_mb = 0\n", "bots.max_storage_mb"),
        ("http_timeout_secs = 0\n", "bots.http_timeout_secs"),
        ("http_timeout_secs = 121\n", "bots.http_timeout_secs"),
        (
            "media_open_timeout_secs = 0\n",
            "bots.media_open_timeout_secs",
        ),
        (
            "media_open_timeout_secs = 61\n",
            "bots.media_open_timeout_secs",
        ),
        (
            "http_requests_per_minute = 0\n",
            "bots.http_requests_per_minute",
        ),
        (
            "storage_writes_per_minute = 60001\n",
            "bots.storage_writes_per_minute",
        ),
    ] {
        let e = with(text).unwrap_err().to_string();
        assert!(e.starts_with(key), "{e}");
    }
}

#[test]
fn bad_hosts_and_proxies_never_echo_the_value() {
    for host in [
        "Example.org",
        "localhost",
        "a.*.org",
        "http://x.org",
        "-a.org",
        "",
    ] {
        let e = with(&format!("network_allow_list = [\"{host}\"]\n")).unwrap_err();
        assert!(matches!(e, ConfigError::BadBotHost(0)), "{host}");
        assert!(host.is_empty() || !e.to_string().contains(host));
    }
    for proxy in [
        "socks5h://user:secret@127.0.0.1:9050",
        "https://p:1",
        "http://",
        "socks5h://h:1/path",
    ] {
        let e = with(&format!("http_proxy = \"{proxy}\"\n")).unwrap_err();
        assert!(matches!(e, ConfigError::BadBotProxy), "{proxy}");
        assert!(!e.to_string().contains("secret"));
    }
    assert!(with("http_proxy = \"http://proxy.lan:3128/\"\n").is_ok());
}

#[test]
fn unknown_bots_keys_are_refused() {
    assert!(matches!(
        with("api_token = \"x\"\n"),
        Err(ConfigError::Syntax { .. })
    ));
}
