//! `zaun-host export` and `zaun-host import` end to end on two data directories: a community
//! made on host A through the engine, handed off by its owner, exported to an encrypted
//! bundle, imported on host B, and its owner back by member key. No network.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use serde_json::{Value, json};
use zaun_community_engine::clock::SystemClock;
use zaun_community_engine::export::{Record, RecordSource};
use zaun_community_engine::transport::FileRef;
use zaun_community_engine::transport::{Inbound, TransportRef};
use zaun_community_engine::{CreationPolicy, Engine, EngineConfig};
use zaun_community_protocol::client::member::{ReauthTarget, reauth_body};
use zaun_community_protocol::client::owner::{
    DescriptorContent, HostInfo, approve_export, create_body, delegate, genesis, next_revision,
    publish_body,
};
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::framing::{
    FragId, Inbound as Frame, Pushed, Reassembler, classify, encode,
};
use zaun_community_protocol::ids::AttachmentId;
use zaun_community_protocol::ids::{Challenge, ChannelId, CommunityId, HostId, Nonce, RequestId};
use zaun_host::files::relay::relay_name;
use zaun_host::keyfile;
use zaun_host::keys::passphrase::Passphrase;
use zaun_host::layout::Layout;
use zaun_host::lock::StoreLock;

const ADDRESS: &str = "simplex:/contact#/?v=2&smp=test";

fn now() -> u64 {
    use zaun_community_engine::clock::Clock;
    SystemClock.now_ms()
}

fn cli(args: &[&str]) -> ExitCode {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    zaun_host::cli::main_with(&owned)
}

fn init(dir: &Path) {
    assert_eq!(
        cli(&["init", "--data-dir", dir.to_str().unwrap()]),
        ExitCode::SUCCESS
    );
}

fn open(dir: &Path) -> Engine {
    let keys = zaun_community_engine::HostKeys {
        host: keyfile::load(&dir.join("host.key")).unwrap(),
        secret: zaun_host::secret_file::load(&dir.join("secret.key")).unwrap(),
    };
    Engine::open(
        &dir.join("host.db"),
        keys,
        EngineConfig {
            creation: CreationPolicy::Open,
            ..EngineConfig::default()
        },
        Arc::new(SystemClock),
    )
    .unwrap()
}

/// One client connection driven straight through an engine.
struct Conn {
    tref: TransportRef,
    reasm: Reassembler,
    challenge: Option<Challenge>,
    host_id: Option<HostId>,
}

impl Conn {
    fn open(engine: &mut Engine, name: &str) -> Self {
        let tref = TransportRef(name.to_owned());
        engine.handle(Inbound::Opened(tref.clone()));
        Self {
            tref,
            reasm: Reassembler::new(),
            challenge: None,
            host_id: None,
        }
    }

    fn call(
        &mut self,
        engine: &mut Engine,
        kind: &str,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        body: Value,
    ) -> Value {
        let rid = RequestId::random().unwrap();
        let mut env = json!({"v": 1, "type": kind, "request_id": rid, "community_id": community, "body": body});
        if let Some(ch) = channel {
            env["channel_id"] = json!(ch);
        }
        let mut replies = Vec::new();
        for text in encode(&env.to_string(), 7_000, FragId::random().unwrap())
            .unwrap()
            .into_messages()
        {
            let effects = engine.handle(Inbound::Text(self.tref.clone(), text));
            replies.extend(
                effects
                    .send
                    .into_iter()
                    .filter(|o| o.to == self.tref)
                    .map(|o| o.text),
            );
        }
        for text in replies {
            let json = match classify(&text) {
                Frame::Whole(j) => j.to_owned(),
                Frame::Fragment(f) => match self.reasm.push(f, now()) {
                    Pushed::Complete(j) => j,
                    _ => continue,
                },
                _ => continue,
            };
            let v: Value = serde_json::from_str(&json).unwrap();
            if v["type"] == "response" && v["request_id"] == json!(rid) {
                return v;
            }
        }
        panic!("no response to {kind}");
    }

    fn hello(&mut self, engine: &mut Engine, community: Option<CommunityId>) -> Value {
        let body = json!({
            "versions": {"min": 1, "max": 1},
            "client_nonce": Nonce::random().unwrap(),
            "capabilities": ["frag"],
            "community_id": community,
        });
        let r = self.call(engine, "session.hello", None, None, body);
        assert_eq!(r["ok"], true, "{r}");
        let w = r["body"].clone();
        self.challenge = Some(serde_json::from_value(w["host_challenge"].clone()).unwrap());
        self.host_id = Some(serde_json::from_value(w["host_id"].clone()).unwrap());
        w
    }
}

fn ok(r: &Value) -> Value {
    assert_eq!(r["ok"], true, "{r}");
    r["body"].clone()
}

fn private(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

struct Made {
    c: CommunityId,
    owner: SecretKey,
    root: SecretKey,
    general: ChannelId,
}

/// The bundle passphrase of [`dirs`], without its trailing newline.
const PASSPHRASE: &[u8] = b"a long bundle passphrase for tests";

/// `SHA3-256` of the bundle's manifest bytes: what `zaun-host export` prints.
fn manifest_hash(bundle: &Path) -> [u8; 32] {
    let mut opener = zaun_host::bundle::Opener::open(bundle, PASSPHRASE).unwrap();
    while let Some(record) = opener.next_record().unwrap() {
        if let Record::Manifest(r) = record {
            let len = u32::from_be_bytes(r[..4].try_into().unwrap()) as usize;
            return content_hash(&r[4..4 + len]);
        }
    }
    panic!("no manifest")
}

/// An `--approval` file: `signer`'s export approval of `bundle` (§4.10).
fn approval_file(made: &Made, bundle: &Path, signer: &SecretKey, name: &str) -> PathBuf {
    let approval = approve_export(signer, made.c, manifest_hash(bundle), now()).unwrap();
    let path = bundle.with_file_name(name);
    std::fs::write(&path, serde_json::to_vec(&approval.to_json()).unwrap()).unwrap();
    path
}

/// On host `a`: a community with one message, then handed off to host `b`.
fn make_and_hand_off(a: &Path, b: &Path) -> Made {
    let mut engine = open(a);
    let mut conn = Conn::open(&mut engine, "owner");
    conn.hello(&mut engine, None);
    let root = SecretKey::generate().unwrap();
    let owner = SecretKey::generate().unwrap();
    let host_a = HostInfo::new(engine.host_public_key().clone(), vec![ADDRESS.into()]);
    let g = genesis(
        &root,
        &SecretKey::generate().unwrap().public_key(),
        &owner.public_key(),
        DescriptorContent::new("Moving house"),
        &host_a,
        now(),
    )
    .unwrap();
    let c = g.community_id();
    let body = create_body(&g, &owner, conn.challenge.unwrap(), "Owner", now()).unwrap();
    let created = ok(&conn.call(
        &mut engine,
        "community.create",
        Some(c),
        None,
        serde_json::to_value(&body).unwrap(),
    ));
    let general: ChannelId =
        serde_json::from_value(created["cursors"]["channels"][0]["channel_id"].clone()).unwrap();
    ok(&conn.call(
        &mut engine,
        "message.send",
        Some(c),
        Some(general),
        json!({"content": "moving day"}),
    ));
    let b_key = keyfile::load(&b.join("host.key")).unwrap().public_key();
    let host_b = HostInfo::new(b_key, vec![ADDRESS.into()]);
    let delegation = delegate(&root, c, &host_b, 2, None, now()).unwrap();
    let (_, publish) = publish_body(
        next_revision(g.descriptor.object(), now()),
        &root,
        Some(&delegation),
        None,
    )
    .unwrap();
    ok(&conn.call(
        &mut engine,
        "community.descriptor.publish",
        Some(c),
        None,
        serde_json::to_value(&publish).unwrap(),
    ));
    Made {
        c,
        owner,
        root,
        general,
    }
}

fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let root = tempfile::Builder::new()
        .prefix("zaun-move")
        .tempdir()
        .unwrap();
    let a = root.path().join("a");
    let b = root.path().join("b");
    init(&a);
    init(&b);
    let pass = root.path().join("bundle.key");
    private(&pass, "a long bundle passphrase for tests\n");
    (root, a, b, pass)
}

#[test]
fn a_community_moves_through_the_command_line() {
    let (root, a, b, pass) = dirs();
    let made = make_and_hand_off(&a, &b);
    let bundle = root.path().join("community.zaun-export");
    let (a_s, b_s, pass_s, bundle_s) = (
        a.to_str().unwrap(),
        b.to_str().unwrap(),
        pass.to_str().unwrap(),
        bundle.to_str().unwrap(),
    );
    let c = made.c.to_b64();

    // Refused while a host holds A's store, and nothing is written.
    {
        let _running = StoreLock::acquire(&a.join("simplex")).unwrap();
        let code = cli(&[
            "export",
            "--data-dir",
            a_s,
            "--community",
            &c,
            "--out",
            bundle_s,
            "--passphrase-file",
            pass_s,
        ]);
        assert_eq!(code, ExitCode::FAILURE);
        assert!(!bundle.exists());
    }
    let export = [
        "export",
        "--data-dir",
        a_s,
        "--community",
        &c,
        "--out",
        bundle_s,
        "--passphrase-file",
        pass_s,
    ];
    assert_eq!(cli(&export), ExitCode::SUCCESS);
    let raw = std::fs::read(&bundle).unwrap();
    assert!(raw.starts_with(b"ZAUNEXP1"));
    assert!(
        !raw.windows(10).any(|w| w == b"moving day"),
        "message text in the clear"
    );
    // Never overwrites.
    assert_eq!(cli(&export), ExitCode::FAILURE);

    let incarnation = open(&b).incarnation();
    // A dry run verifies and keeps nothing: the real import below still succeeds.
    assert_eq!(
        cli(&[
            "import",
            "--dry-run",
            "--data-dir",
            b_s,
            "--passphrase-file",
            pass_s,
            bundle_s
        ]),
        ExitCode::SUCCESS
    );
    let approval = approval_file(&made, &bundle, &made.root, "approval.json");
    let approval_s = approval.to_str().unwrap();
    let import = |pass: &str, approval: Option<&str>| {
        let mut args = vec!["import", "--data-dir", b_s, "--passphrase-file", pass];
        if let Some(a) = approval {
            args.extend(["--approval", a]);
        }
        args.push(bundle_s);
        cli(&args)
    };
    // A wrong passphrase imports nothing.
    let wrong = root.path().join("wrong.key");
    private(&wrong, "not the bundle passphrase at all");
    let wrong_s = wrong.to_str().unwrap();
    assert_eq!(import(wrong_s, Some(approval_s)), ExitCode::FAILURE);
    // §4.10: without the owner's approval, or with one not by the root key, nothing moves.
    assert_ne!(import(pass_s, None), ExitCode::SUCCESS);
    let by_owner = approval_file(&made, &bundle, &made.owner, "by-owner.json");
    assert_eq!(
        import(pass_s, Some(by_owner.to_str().unwrap())),
        ExitCode::FAILURE
    );
    assert_eq!(import(pass_s, Some(approval_s)), ExitCode::SUCCESS);
    // Every client of B resyncs: the import gave host.db a new incarnation (§6.3).
    assert_ne!(open(&b).incarnation(), incarnation);
    // Twice is refused.
    assert_eq!(import(pass_s, Some(approval_s)), ExitCode::FAILURE);

    // On B the owner binds by member key and finds the history.
    let mut engine = open(&b);
    let mut conn = Conn::open(&mut engine, "owner-on-b");
    let welcome = conn.hello(&mut engine, Some(made.c));
    assert!(welcome["descriptor"].is_object());
    let target = ReauthTarget {
        community_id: made.c,
        host_id: conn.host_id.unwrap(),
        delegation_epoch: 2,
        host_challenge: conn.challenge.unwrap(),
    };
    let body = reauth_body(&made.owner, target, now()).unwrap();
    let bound = ok(&conn.call(
        &mut engine,
        "migration.reauth",
        Some(made.c),
        None,
        serde_json::to_value(&body).unwrap(),
    ));
    assert_eq!(bound["state"], json!({"t": "active"}));
    let history = ok(&conn.call(
        &mut engine,
        "message.history",
        Some(made.c),
        Some(made.general),
        json!({"limit": 10}),
    ));
    assert_eq!(history["messages"][0]["content"], "moving day", "{history}");
}

#[test]
fn a_host_the_owner_did_not_name_refuses_the_bundle() {
    let (root, a, b, pass) = dirs();
    let made = make_and_hand_off(&a, &b);
    let third = root.path().join("c");
    init(&third);
    let bundle = root.path().join("community.zaun-export");
    let (pass_s, bundle_s) = (pass.to_str().unwrap(), bundle.to_str().unwrap());
    assert_eq!(
        cli(&[
            "export",
            "--data-dir",
            a.to_str().unwrap(),
            "--community",
            &made.c.to_b64(),
            "--out",
            bundle_s,
            "--passphrase-file",
            pass_s
        ]),
        ExitCode::SUCCESS
    );
    let approval = approval_file(&made, &bundle, &made.root, "approval.json");
    assert_eq!(
        cli(&[
            "import",
            "--data-dir",
            third.to_str().unwrap(),
            "--passphrase-file",
            pass_s,
            "--approval",
            approval.to_str().unwrap(),
            bundle_s
        ]),
        ExitCode::FAILURE
    );
    let engine = open(&third);
    drop(engine);
    let rows: i64 = rusqlite::Connection::open(third.join("host.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM communities", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn a_community_is_purged_through_the_command_line() {
    let (_root, a, b, _) = dirs();
    let made = make_and_hand_off(&a, &b);
    let c = made.c.to_b64();
    let a_s = a.to_str().unwrap();
    let files = a.join("simplex").join("zaun-attachments").join(&c);
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("photo"), b"bytes").unwrap();
    // A member's relay-only file the host took over: its sender description is in the SimpleX
    // store, and its attachment in the trash.
    let file = FileRef {
        community: made.c,
        attachment: AttachmentId::from_bytes([6; 16]),
    };
    adopted_upload(&a, &relay_name(file));
    rusqlite::Connection::open(a.join("host.db"))
        .unwrap()
        .execute(
            "INSERT INTO attachment_trash (community_id, attachment_id) VALUES (?1, ?2)",
            rusqlite::params![made.c.as_bytes(), file.attachment.as_bytes()],
        )
        .unwrap();
    assert_eq!(stored_uploads(&a), [relay_name(file)]);
    let purge = ["purge", "--data-dir", a_s, "--community", &c, "--yes"];
    // Refused while a host holds the store, and without --yes.
    {
        let _running = StoreLock::acquire(&a.join("simplex")).unwrap();
        assert_eq!(cli(&purge), ExitCode::FAILURE);
    }
    assert_eq!(cli(&purge[..5]), ExitCode::FAILURE);
    assert!(files.exists(), "nothing deleted yet");
    let db = std::fs::read(a.join("host.db")).unwrap();
    assert!(db.windows(10).any(|w| w == b"moving day"));

    assert_eq!(cli(&purge), ExitCode::SUCCESS);
    assert!(!files.exists(), "the attachment files went too");
    assert!(stored_uploads(&a).is_empty(), "the adopted upload went too");
    let mut on_disk = std::fs::read(a.join("host.db")).unwrap();
    on_disk.extend(std::fs::read(a.join("host.db-wal")).unwrap_or_default());
    assert!(!on_disk.windows(10).any(|w| w == b"moving day"));
    // Gone: a second purge finds nothing; compact still works.
    assert_eq!(cli(&purge), ExitCode::FAILURE);
    assert_eq!(cli(&["compact", "--data-dir", a_s]), ExitCode::SUCCESS);
}

/// A file server nothing answers: no request of these tests reaches the network.
const XFTP: &str = "xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@127.0.0.1:1";

fn store_client(dir: &Path) -> simplex_client::ClientBuilder {
    let layout = Layout::new(dir);
    let pass = Passphrase::read_file(&layout.passphrase_file()).unwrap();
    simplex_client::Client::builder(layout.simplex_dir()).key(pass.expose())
}

/// Takes over a one-chunk upload on [`XFTP`] as `name` in `dir`'s SimpleX store, as the host
/// does for a relay-only file, then stops the client.
fn adopted_upload(dir: &Path, name: &str) {
    use simplex_client::xftp::CHUNK_SIZE_0;
    use simplex_client::xftp::description::{
        ChunkReplica, FileChunk, FileDescription, Party, encode_description,
    };
    let sender = encode_description(&FileDescription {
        party: Party::Sender,
        size: u64::from(CHUNK_SIZE_0),
        digest: vec![3; 64],
        key: vec![4; 32],
        nonce: vec![5; 24],
        chunk_size: CHUNK_SIZE_0,
        chunks: vec![FileChunk {
            chunk_no: 1,
            chunk_size: CHUNK_SIZE_0,
            digest: vec![7; 32],
            replicas: vec![ChunkReplica {
                server: XFTP.parse().unwrap(),
                replica_id: vec![1; 24],
                replica_key: vec![2; 48],
            }],
        }],
        redirect: None,
    });
    let server = simplex_client::agent::testing::FakeSmp::new();
    let client = store_client(dir)
        .name("host")
        .start_in_memory_with_file_servers(&server, &[XFTP.to_owned()])
        .unwrap();
    let sender = simplex_client::types::model::SenderDescription::new(sender);
    client
        .adopt_upload(name, sender, "a.png", 1_000, Some(4_000_000_000))
        .unwrap();
    client.close();
}

fn stored_uploads(dir: &Path) -> Vec<String> {
    store_client(dir).stored_uploads().unwrap()
}
