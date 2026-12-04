//! Registry tests with keys and packages made here; registries are read from mirror
//! directories, or from a scripted fetcher under the real download rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod check;
mod fetch;
mod kind;
mod offline;
mod resolve;

use std::path::PathBuf;

/// A fresh directory under the target's temporary directory.
pub(super) fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/registry-tests")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
