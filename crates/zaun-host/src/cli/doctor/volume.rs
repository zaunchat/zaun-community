//! `disk encryption`: whether the data directory is on an encrypted volume (best effort,
//! Linux). `host.db` keeps message text in plaintext (the host is a trusted content
//! processor), so it belongs on LUKS or another encrypted disk (`hosting.md`, "Disk
//! encryption"). Reads `/proc/self/mountinfo` and sysfs only; a disk encrypted below the
//! operating system (an encrypted cloud volume) cannot be seen, so this never fails.

use std::path::{Path, PathBuf};

use super::Report;

/// The label of the check.
pub(super) const LABEL: &str = "disk encryption";
/// How deep the device stack is followed (LVM on LUKS on a partition is three).
const MAX_DEPTH: usize = 8;

/// The mount holding a path, from one `mountinfo` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mount {
    pub(super) point: PathBuf,
    pub(super) dev: String,
    pub(super) fstype: String,
    pub(super) source: String,
}

/// `\040`-style octal escapes of `mountinfo` undone.
fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut rest = field;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        let code = rest
            .get(i + 1..i + 4)
            .and_then(|o| u8::from_str_radix(o, 8).ok());
        match code {
            Some(c) => {
                out.push(char::from(c));
                rest = &rest[i + 4..];
            }
            None => {
                out.push('\\');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The mount that holds `path`: the longest mount point above it, the last one listed when
/// one point is mounted twice (it shadows the earlier).
pub(super) fn mount_of(mountinfo: &str, path: &Path) -> Option<Mount> {
    let mut best: Option<Mount> = None;
    for line in mountinfo.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let left: Vec<&str> = left.split(' ').collect();
        let mut right = right.split(' ');
        let (Some(dev), Some(point), Some(fstype), Some(source)) =
            (left.get(2), left.get(4), right.next(), right.next())
        else {
            continue;
        };
        let point = PathBuf::from(unescape(point));
        let longer = best
            .as_ref()
            .is_none_or(|b| point.as_os_str().len() >= b.point.as_os_str().len());
        if path.starts_with(&point) && longer {
            best = Some(Mount {
                point,
                dev: (*dev).to_owned(),
                fstype: fstype.to_owned(),
                source: unescape(source),
            });
        }
    }
    best
}

/// Whether the block device at `dev` (a sysfs device directory) or one below it is a
/// dm-crypt mapping.
fn crypt_below(dev: &Path, depth: usize) -> bool {
    let uuid = std::fs::read_to_string(dev.join("dm").join("uuid")).unwrap_or_default();
    if uuid.starts_with("CRYPT-") {
        return true;
    }
    if depth == 0 {
        return false;
    }
    std::fs::read_dir(dev.join("slaves"))
        .is_ok_and(|entries| entries.flatten().any(|e| crypt_below(&e.path(), depth - 1)))
}

/// The sysfs directory of `mount`'s device, if sysfs knows it.
fn sys_device(mount: &Mount, sys: &Path) -> Option<PathBuf> {
    let by_number = sys.join("dev").join("block").join(&mount.dev);
    if by_number.exists() {
        return Some(by_number);
    }
    // btrfs and others report an anonymous device number: go by the source device.
    let name = std::fs::canonicalize(&mount.source)
        .ok()?
        .file_name()?
        .to_owned();
    Some(sys.join("class").join("block").join(name)).filter(|p| p.exists())
}

/// Reports whether `dir` is on an encrypted volume.
pub(super) fn check(dir: &Path, mountinfo: Option<&str>, sys: &Path, report: &mut Report) {
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
    let Some(mount) = mountinfo.and_then(|m| mount_of(m, &dir)) else {
        report.warn(LABEL, "cannot tell: /proc/self/mountinfo is not readable");
        return;
    };
    let on = format!(
        "{} is on {} ({})",
        dir.display(),
        mount.point.display(),
        mount.fstype
    );
    let fs = mount.fstype.as_str();
    if fs == "ecryptfs" || ["fuse.gocryptfs", "fuse.cryfs", "fuse.securefs"].contains(&fs) {
        report.ok(LABEL, format!("{on}: an encrypting file system"));
    } else if fs == "tmpfs" || fs == "ramfs" {
        report.warn(LABEL, format!("{on}: in memory, lost at reboot"));
    } else {
        match sys_device(&mount, sys) {
            Some(dev) if crypt_below(&dev, MAX_DEPTH) => {
                report.ok(LABEL, format!("{on}: dm-crypt (LUKS)"));
            }
            Some(_) => report.warn(
                LABEL,
                format!(
                    "{on}: not on dm-crypt; host.db keeps message text in plaintext, so use \
                     LUKS or an encrypted disk (ignore this if the disk is encrypted below the \
                     system, as an encrypted cloud volume is)"
                ),
            ),
            None => report.warn(
                LABEL,
                format!("{on}: cannot tell whether {} is encrypted", mount.source),
            ),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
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
}
