//! A removed bot's storage folder is deleted (specification §8.13 `bot.remove{delete_data}`).
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(
    clippy::disallowed_methods,
    reason = "a test waits for a background thread"
)]

use std::path::PathBuf;
use std::time::Duration;

use zaun_bot_runtime::{Runtime, RuntimeConfig};

#[test]
fn delete_data_removes_the_bots_folder_and_only_it() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::start(RuntimeConfig {
        cache_dir: None,
        storage_dir: PathBuf::from(dir.path()),
        ..RuntimeConfig::default()
    })
    .unwrap();
    for bot in ["gone", "kept"] {
        std::fs::create_dir_all(dir.path().join(bot)).unwrap();
        std::fs::write(dir.path().join(bot).join("kv.db"), b"data").unwrap();
    }
    runtime.delete_data("gone").unwrap();
    for _ in 0..100 {
        if !dir.path().join("gone").exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!dir.path().join("gone").exists());
    assert!(dir.path().join("kept").join("kv.db").exists());
    // A missing folder is fine; an id that is not base64url is refused.
    runtime.delete_data("never").unwrap();
    assert!(runtime.delete_data("../kept").is_err());
    assert!(dir.path().join("kept").exists());
}
