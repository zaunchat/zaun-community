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

fn temp_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "zaun-control-{}-{}",
        std::process::id(),
        zaun_community_protocol::ids::RequestId::random()
            .unwrap()
            .to_b64()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

#[test]
fn a_request_reaches_the_control_and_its_answer_comes_back() {
    let dir = temp_dir();
    let path = dir.join("control.sock");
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
