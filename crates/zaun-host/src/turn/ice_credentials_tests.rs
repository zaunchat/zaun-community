use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::log::Level;

/// Replaces `path` as a credentials timer would: a new private file renamed over it.
fn rewrite(path: &Path, text: &str) {
    let tmp = path.with_extension("tmp");
    private_file::create(&tmp, text.as_bytes()).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

fn pair(u: &str, c: &str) -> (String, String) {
    (u.to_owned(), c.to_owned())
}

fn file() -> (tempfile::TempDir, PathBuf, CredentialsFile) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("turn.toml");
    private_file::create(&path, b"username = \"a\"\ncredential = \"first\"\n").unwrap();
    let f = CredentialsFile::open(path.clone(), Logger::new(Level::Off)).unwrap();
    (dir, path, f)
}

#[test]
fn a_rewritten_file_is_handed_out_on_the_next_call() {
    let (_dir, path, f) = file();
    assert_eq!(f.current(), Some(pair("a", "first")));
    rewrite(
        &path,
        "username = \"1733300000:zaun\"\ncredential = \"second\"\n",
    );
    assert_eq!(f.current(), Some(pair("1733300000:zaun", "second")));
    // Same length, new file: still picked up.
    rewrite(
        &path,
        "username = \"1733300001:zaun\"\ncredential = \"third!\"\n",
    );
    assert_eq!(f.current(), Some(pair("1733300001:zaun", "third!")));
}

#[test]
fn an_unchanged_file_is_not_read_again() {
    let (_dir, path, f) = file();
    // A read would now refuse the file; an unchanged stamp means no read, no warning.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(f.refresh(), None);
    assert_eq!(f.current(), Some(pair("a", "first")));
}

#[test]
fn a_bad_rewrite_keeps_the_last_good_credentials_and_warns_once() {
    let (_dir, path, f) = file();
    // Malformed (a half-written file): one warning that never repeats the file.
    rewrite(&path, "username = \"b\"\ncredential = \"leak");
    let warning = f.refresh().expect("a warning");
    assert!(warning.contains("ice_credentials_file"), "{warning}");
    assert!(!warning.contains("leak"), "{warning}");
    assert_eq!(f.refresh(), None, "one warning per run of failures");
    assert_eq!(f.current(), Some(pair("a", "first")));

    // Readable by others, then gone: still the last good ones, still no new warning.
    rewrite(&path, "username = \"b\"\ncredential = \"open\"\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(f.refresh(), None);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(f.refresh(), None);
    assert_eq!(f.current(), Some(pair("a", "first")));

    // Fixed: the new credentials, and the next failure warns again.
    rewrite(&path, "username = \"c\"\ncredential = \"fixed\"\n");
    assert_eq!(f.current(), Some(pair("c", "fixed")));
    rewrite(&path, "password = \"hunter2\"\n");
    let warning = f.refresh().expect("a warning after recovering");
    assert!(!warning.contains("hunter2"), "{warning}");
    assert_eq!(f.current(), Some(pair("c", "fixed")));
}

#[test]
fn a_bad_file_at_start_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("turn.toml");
    let log = Logger::new(Level::Off);
    assert!(CredentialsFile::open(path.clone(), log).is_err(), "missing");
    private_file::create(&path, b"username = \"a\"\n").unwrap();
    assert!(CredentialsFile::open(path, log).is_err(), "no credential");
}
