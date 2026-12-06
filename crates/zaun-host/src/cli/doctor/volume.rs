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
#[path = "volume_tests.rs"]
mod tests;
