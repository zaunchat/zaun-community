//! `on-review` with a real 0.4.0 guest (`tests/guests/review`, a word filter): every review
//! item gets one verdict, within the time the host gives it; bots built before 0.4.0 still
//! load and answer `Unavailable`. Building the guests needs the `wasm32-wasip2` target, so
//! these run only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(clippy::disallowed_methods, reason = "a test measures real time")]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::json;
use zaun_bot_runtime::{
    BotInput, Grants, HostLink, Limits, ReviewVerdict, Runtime, RuntimeConfig, RuntimeReport,
    VoiceOp, VoiceReply,
};

struct NoLink;

impl HostLink for NoLink {
    fn command(&self, _: &str, _: Option<&str>, _: String) -> Result<String, String> {
        Ok("{}".to_owned())
    }
    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED_FEATURE"}"#.to_owned())
    }
    fn voice(&self, _: VoiceOp) -> Result<VoiceReply, String> {
        Err(r#"{"code":"UNSUPPORTED"}"#.to_owned())
    }
}

fn enabled() -> bool {
    std::env::var("ZAUN_BOT_GUEST_TESTS").is_ok_and(|v| v == "1")
}

fn build(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = dir.join("../../target/guests");
    let status =
        std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-wasip2",
                "--manifest-path",
            ])
            .arg(dir.join(format!("tests/guests/{name}/Cargo.toml")))
            .arg("--target-dir")
            .arg(&target)
            .status()
            .unwrap();
    assert!(status.success(), "guest build failed");
    std::fs::read(target.join(format!("wasm32-wasip2/release/zaun_bot_test_{name}.wasm"))).unwrap()
}

fn filter() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("review"))
}

fn echo3() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("echo3"))
}

fn start(component: &[u8]) -> (Runtime, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::start(RuntimeConfig {
        cache_dir: None,
        storage_dir: PathBuf::from(dir.path()),
        ..RuntimeConfig::default()
    })
    .unwrap();
    let grants = Grants::default();
    let link = Box::new(NoLink);
    runtime
        .load(
            "bot1",
            component,
            grants,
            Limits::default(),
            link,
            Vec::new(),
        )
        .unwrap();
    (runtime, dir)
}

/// The JSON the engine hands a review bot.
fn item(kind: &str, content: &str, permissions: u64) -> String {
    json!({
        "kind": kind, "channel_id": "c1", "message_id": "m1", "author_id": "u1",
        "author_role_ids": ["r1"], "author_permissions": permissions, "content": content,
        "embeds": [], "mentions": {"everyone": false, "members": [], "roles": []},
        "attachments": [{"attachment_id": "a1", "name": "x.png", "size": 3, "mime": "image/png",
            "sha3_256": "AAAA", "availability": "stored"}],
        "reply_to": null,
        "sticker_ids": if content == "sticker" { json!(["s-ok", "s-banned"]) } else { json!([]) },
        "previous_content": if kind == "edit" { json!("before") } else { json!(null) },
    })
    .to_string()
}

/// Asks the bot about `json` with `within` to answer; its verdict and how long it took.
fn ask(rt: &Runtime, id: u64, json: String, within: Duration) -> (ReviewVerdict, Duration) {
    let start = Instant::now();
    rt.deliver(
        "bot1",
        BotInput::Review {
            review_id: id,
            item: json,
            within,
        },
    )
    .unwrap();
    let rx = rt.reports();
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).expect("a verdict") {
            RuntimeReport::Verdict {
                review_id, verdict, ..
            } if review_id == id => {
                return (verdict, start.elapsed());
            }
            _ => {}
        }
    }
}

const SECOND: Duration = Duration::from_secs(1);
/// A budget no review here should need, for checks about the verdict rather than its timing:
/// a slow CI runner's first call also pays for the guest's start.
const ROOMY: Duration = Duration::from_secs(10);

#[test]
fn a_0_4_0_guest_allows_blocks_and_flags() {
    if !enabled() {
        return;
    }
    let (rt, _dir) = start(filter());
    assert_eq!(
        ask(&rt, 1, item("post", "hello", 0), ROOMY).0,
        ReviewVerdict::Allow
    );
    let (stickers, _) = ask(&rt, 7, item("post", "sticker", 0), ROOMY);
    assert_eq!(
        stickers,
        ReviewVerdict::Block("sticker 2 is not allowed".into())
    );
    let (blocked, _) = ask(&rt, 2, item("post", "a BADWORD", 0), ROOMY);
    assert_eq!(blocked, ReviewVerdict::Block("no bad words here".into()));
    let (flagged, _) = ask(&rt, 3, item("post", "buy spam", 0), ROOMY);
    assert_eq!(
        flagged,
        ReviewVerdict::Flag("1 attachment(s), looks like spam".into())
    );
    // The bot skips moderators by its own choice, from the item's permissions.
    assert_eq!(
        ask(&rt, 4, item("post", "badword", 1 << 18), ROOMY).0,
        ReviewVerdict::Allow
    );
    let (edit, _) = ask(&rt, 5, item("edit", "after", 0), ROOMY);
    assert_eq!(
        edit,
        ReviewVerdict::Block("edit of \"before\" by u1".into())
    );
}

#[test]
fn a_review_that_runs_too_long_or_traps_is_unavailable_in_time() {
    if !enabled() {
        return;
    }
    let (rt, _dir) = start(filter());
    ask(&rt, 1, item("post", "warm up", 0), ROOMY);
    let budget = Duration::from_millis(300);
    let (looped, took) = ask(&rt, 2, item("post", "loop", 0), budget);
    assert_eq!(looped, ReviewVerdict::Unavailable);
    assert!(
        took < budget + Duration::from_millis(400),
        "stopped at its budget: {took:?}"
    );
    let (trapped, _) = ask(&rt, 3, item("post", "trap", 0), SECOND);
    assert_eq!(trapped, ReviewVerdict::Unavailable);
    // While the instance waits out its restart backoff, items are unavailable at once.
    let (waiting, took) = ask(&rt, 4, item("post", "fine", 0), SECOND);
    assert_eq!(waiting, ReviewVerdict::Unavailable);
    assert!(took < Duration::from_millis(200), "{took:?}");
    // Then it starts again and reviews on.
    std::thread::sleep(Duration::from_millis(1_500));
    let (after, _) = ask(&rt, 5, item("post", "fine", 0), ROOMY);
    assert_eq!(after, ReviewVerdict::Allow);
}

#[test]
fn a_0_3_0_guest_still_loads_and_has_no_verdict() {
    if !enabled() {
        return;
    }
    let (rt, _dir) = start(echo3());
    assert_eq!(
        ask(&rt, 1, item("post", "hello", 0), ROOMY).0,
        ReviewVerdict::Unavailable
    );
}

/// The time an allowing 0.4.0 bot adds to a post, from delivery to verdict (no engine).
#[test]
fn an_allowing_review_adds_little_latency() {
    if !enabled() {
        return;
    }
    let (rt, _dir) = start(filter());
    ask(&rt, 0, item("post", "warm up", 0), ROOMY);
    let mut took: Vec<Duration> = (1..=200)
        .map(|i| ask(&rt, i, item("post", "hello", 0), SECOND).1)
        .collect();
    took.sort();
    let (p50, p99) = (took[took.len() / 2], took[took.len() * 99 / 100]);
    eprintln!("on-review allow round trip: p50 {p50:?}, p99 {p99:?}");
    assert!(p99 < Duration::from_millis(100), "p99 {p99:?}");
}
