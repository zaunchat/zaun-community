//! Every integration test of this crate, in one test binary: each file under `tests/` is a
//! module here (one binary links once, where a binary per file linked the crate graph each
//! time). A new test file needs its `mod` line below; `every_test_file_is_a_module` checks.
//! Shared helpers are modules here too (`use crate::support;` in a test file).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod compat;
mod guest;
mod packages;
mod review_guest;
mod semver_link;
mod storage;

/// Cargo finds no test file by itself (`autotests = false`): each must be a module above.
#[test]
fn every_test_file_is_a_module() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let main = std::fs::read_to_string(dir.join("main.rs")).unwrap();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().is_some_and(|e| e == "rs") && stem != "main" {
            assert!(
                main.contains(&format!("\nmod {stem};\n")),
                "tests/{stem}.rs is not in tests/main.rs"
            );
        }
    }
}
