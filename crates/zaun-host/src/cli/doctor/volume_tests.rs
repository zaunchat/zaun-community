use super::*;
use crate::cli::doctor::Level;

const MOUNTINFO: &str = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
40 22 253:0 / /srv rw,relatime shared:2 - ext4 /dev/mapper/vg-srv rw
41 40 0:45 / /srv/my\\040data rw - tmpfs tmpfs rw
";

#[test]
fn the_longest_mount_point_above_the_directory_holds_it() {
    let m = mount_of(MOUNTINFO, Path::new("/srv/zaun")).unwrap();
    assert_eq!((m.dev.as_str(), m.fstype.as_str()), ("253:0", "ext4"));
    let m = mount_of(MOUNTINFO, Path::new("/srv/my data/x")).unwrap();
    assert_eq!(m.fstype, "tmpfs");
    // `/srvx` is not under `/srv`.
    assert_eq!(
        mount_of(MOUNTINFO, Path::new("/srvx")).unwrap().dev,
        "259:2"
    );
}

/// A fake sysfs: `253:0` is LVM on `dm-1`, which is LUKS; `259:2` a plain partition.
fn sysfs(luks: bool) -> tempfile::TempDir {
    let sys = tempfile::tempdir().unwrap();
    let lvm = sys.path().join("dev/block/253:0");
    std::fs::create_dir_all(lvm.join("dm")).unwrap();
    std::fs::write(lvm.join("dm/uuid"), "LVM-abc\n").unwrap();
    let below = lvm.join("slaves/dm-1");
    std::fs::create_dir_all(below.join("dm")).unwrap();
    let uuid = if luks {
        "CRYPT-LUKS2-0123-root\n"
    } else {
        "PLAIN-x\n"
    };
    std::fs::write(below.join("dm/uuid"), uuid).unwrap();
    std::fs::create_dir_all(sys.path().join("dev/block/259:2")).unwrap();
    sys
}

fn run(path: &str, sys: &Path) -> (Level, String) {
    let mut report = Report::default();
    check(Path::new(path), Some(MOUNTINFO), sys, &mut report);
    let c = report.get(LABEL).unwrap();
    (c.level, c.detail.clone())
}

#[test]
fn lvm_on_luks_is_encrypted_and_a_plain_partition_warns() {
    let sys = sysfs(true);
    assert_eq!(run("/srv/zaun", sys.path()).0, Level::Ok);
    let (level, detail) = run("/var/lib/zaun-host", sys.path());
    assert_eq!(level, Level::Warn);
    assert!(detail.contains("not on dm-crypt"), "{detail}");
    let plain = sysfs(false);
    assert_eq!(run("/srv/zaun", plain.path()).0, Level::Warn);
}

#[test]
fn memory_and_unknown_devices_warn_and_nothing_fails() {
    let sys = sysfs(true);
    let (level, detail) = run("/srv/my data", sys.path());
    assert_eq!(level, Level::Warn);
    assert!(detail.contains("in memory"), "{detail}");
    let empty = tempfile::tempdir().unwrap();
    let (level, detail) = run("/srv/zaun", empty.path());
    assert_eq!(level, Level::Warn);
    assert!(detail.contains("cannot tell"), "{detail}");
    let mut report = Report::default();
    check(Path::new("/srv"), None, sys.path(), &mut report);
    assert_eq!(report.get(LABEL).unwrap().level, Level::Warn);
}
