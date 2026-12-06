use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::log::{Level, Logger};

/// Records requests and echoes their op.
#[derive(Default)]
struct Echo(Mutex<Vec<BotRequest>>);

impl BotControl for Echo {
    fn handle(&self, request: BotRequest) -> Value {
        let op = serde_json::to_value(&request).unwrap()["op"].clone();
        self.0.lock().unwrap().push(request);
        json!({ "ok": op })
    }
}

/// A fresh private directory for a socket. The name is short because a socket path must fit
/// `sockaddr_un` (about 107 bytes), and the gate's `TMPDIR` sits deep inside the repo.
fn temp_dir() -> std::path::PathBuf {
    let id = zaun_community_protocol::ids::RequestId::random()
        .unwrap()
        .to_b64();
    let dir = std::env::temp_dir().join(format!("zc-{}", &id[..8]));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

/// `dir/control.sock`, or `None` (with a note) when `TMPDIR` is too deep for a socket path.
fn socket_in(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let path = dir.join("control.sock");
    if path.as_os_str().len() < 100 {
        return Some(path);
    }
    eprintln!(
        "skipped: socket path {} is too long for sockaddr_un; set a shorter TMPDIR",
        path.display()
    );
    let _ = std::fs::remove_dir_all(dir);
    None
}

#[test]
fn a_request_reaches_the_control_and_its_answer_comes_back() {
    let dir = temp_dir();
    let Some(path) = socket_in(&dir) else { return };
    // A stale socket from a killed host is replaced.
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    let echo = Arc::new(Echo::default());
    let mut server = ControlServer::start(&path, echo.clone(), Logger::new(Level::Off)).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let list = BotRequest::List { community: None };
    assert_eq!(request(&path, &list).unwrap(), json!({"ok": "list"}));
    let grant = BotRequest::Grant {
        community: "c".into(),
        bot: "b".into(),
        permissions: Some("65536".into()),
        capabilities: vec!["network:api.example.org".into()],
    };
    assert_eq!(request(&path, &grant).unwrap(), json!({"ok": "grant"}));
    assert_eq!(*echo.0.lock().unwrap(), [list, grant]);

    // Garbage gets a refusal that does not repeat it.
    let mut raw = UnixStream::connect(&path).unwrap();
    raw.write_all(b"{\"op\":\"steal\",\"secret\":\"hunter2\"}\n")
        .unwrap();
    let mut answer = String::new();
    std::io::Read::read_to_string(&mut raw, &mut answer).unwrap();
    assert!(answer.contains("bad request") && !answer.contains("hunter2"));

    server.stop();
    assert!(!path.exists());
    assert!(matches!(
        request(&path, &BotRequest::List { community: None }),
        Err(crate::HostError::Invalid(_))
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn not_wired_refuses_and_a_plain_file_is_never_replaced() {
    let answer = NotWired.handle(BotRequest::List { community: None });
    assert_eq!(refusal(&answer), Some("bots not wired yet"));
    let dir = temp_dir();
    let path = dir.join("control.sock");
    std::fs::write(&path, b"keep").unwrap();
    assert!(ControlServer::start(&path, Arc::new(NotWired), Logger::new(Level::Off)).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"keep");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn registry_requests_round_trip_and_old_requests_still_read() {
    let find = Find {
        registry: Some("acme".into()),
        prerelease: true,
        sha3: None,
        yank_confirmed: true,
    };
    let requests = [
        BotRequest::Install {
            community: "C".into(),
            source: "org.acme.ping@1.0.0".into(),
            grant: None,
            find: find.clone(),
        },
        BotRequest::Inspect {
            source: "x.zbot".into(),
            find: Find::default(),
        },
        BotRequest::Search {
            registry: None,
            query: "ping".into(),
        },
        BotRequest::Update {
            community: "C".into(),
            bot: None,
            source: None,
            check: true,
            sha3: None,
        },
    ];
    for r in requests {
        let line = serde_json::to_string(&r).unwrap();
        assert_eq!(
            serde_json::from_str::<BotRequest>(&line).unwrap(),
            r,
            "{line}"
        );
    }
    // A request from before registries reads with the defaults.
    let old: BotRequest =
        serde_json::from_value(json!({"op": "install", "community": "C", "source": "/p.zbot"}))
            .unwrap();
    assert_eq!(
        old,
        BotRequest::Install {
            community: "C".into(),
            source: "/p.zbot".into(),
            grant: None,
            find: Find::default(),
        }
    );
    assert_eq!(
        PackageArg::parse("org.acme.ping@1.2.0"),
        PackageArg::App {
            app_id: "org.acme.ping".into(),
            version: Some("1.2.0".into())
        }
    );
    assert_eq!(
        PackageArg::parse("dir/ping"),
        PackageArg::File("dir/ping".into())
    );
    assert_eq!(
        PackageArg::parse("ping.zbot"),
        PackageArg::File("ping.zbot".into())
    );
    assert_eq!(
        PackageArg::parse("https://x.org/p"),
        PackageArg::Url("https://x.org/p".into())
    );
}

#[test]
fn only_the_hosts_user_or_root_may_connect() {
    use super::server::peer_allowed;
    assert!(peer_allowed(1000, 1000));
    assert!(peer_allowed(0, 1000));
    assert!(!peer_allowed(1001, 1000));
    assert!(peer_allowed(0, 0));
}

#[test]
fn no_staging_directory_is_left_behind() {
    let dir = temp_dir();
    let path = dir.join("control.sock");
    let server =
        ControlServer::start(&path, Arc::new(Echo::default()), Logger::new(Level::Off)).unwrap();
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["control.sock"]);
    drop(server);
}
