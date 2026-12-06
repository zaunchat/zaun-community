use std::os::unix::fs::PermissionsExt;

use super::*;

#[test]
fn a_failed_init_leaves_nothing_behind_and_can_run_again() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    // The config's parent is a file, so writing the config (the last step) fails.
    let blocker = root.path().join("blocker");
    std::fs::write(&blocker, b"").unwrap();
    assert!(init(&dir, Some(blocker.join("zaun-host.toml")), &[], &[]).is_err());
    let layout = Layout::new(&dir);
    for left in [
        layout.host_key(),
        layout.secret_key(),
        layout.passphrase_file(),
        layout.host_db(),
    ] {
        assert!(!left.exists(), "{} left behind", left.display());
    }
    init(&dir, None, &[], &[]).unwrap();
    assert!(layout.host_key().exists() && layout.config_file().exists());
}

#[test]
fn a_leftover_passphrase_file_is_kept_and_a_loose_data_dir_is_closed() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let layout = Layout::new(&dir);
    let pass = Passphrase::generate().unwrap();
    pass.write_new(&layout.passphrase_file()).unwrap();
    init(&dir, None, &[], &[]).unwrap();
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    let kept = Passphrase::read_file(&layout.passphrase_file()).unwrap();
    assert_eq!(kept.expose(), pass.expose());
}
